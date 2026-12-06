/**
 * truST LSP Client
 *
 * JSON-RPC client for truST Language Server.
 * Handles lifecycle, message parsing, and request/response correlation.
 *
 * v3.0: Migrated from `child_process.spawn` to `Bun.spawn` for full Bun-native
 * operation. The `Subprocess` type from Bun replaces Node's `ChildProcess`.
 *
 * Bun.spawn differences vs Node child_process:
 *   - stdin: "pipe" returns a FileSink (not a WritableStream)
 *   - stdout/stderr: "pipe" returns a ReadableStream<Uint8Array> (or number for fd)
 *   - process events: use `proc.exited` (Promise<number>) instead of "exit" event
 *   - kill(): same signature, returns void
 */

import { EventEmitter } from "node:events";
import type { Subprocess } from "bun";

export interface LSPPosition {
	line: number;
	character: number;
}

export interface LSPRange {
	start: LSPPosition;
	end: LSPPosition;
}

export interface LSPLocation {
	uri: string;
	range: LSPRange;
}

export interface LSPSymbol {
	name: string;
	kind: number;
	location?: LSPLocation;
	range?: LSPRange;
	selectionRange?: LSPRange;
	containerName?: string;
	children?: LSPSymbol[];
	detail?: string;
}

export interface LSPDiagnostic {
	range: LSPRange;
	severity?: number;
	code?: string | number;
	message: string;
	source?: string;
}

export interface LSPReference {
	uri: string;
	range: LSPRange;
}

export interface LSPCallHierarchyItem {
	name: string;
	kind: number;
	uri: string;
	range: LSPRange;
	selectionRange: LSPRange;
	detail?: string;
	data?: unknown;
}

export interface LSPCallHierarchyIncomingCall {
	from: LSPCallHierarchyItem;
	fromRanges: LSPRange[];
}

export interface LSPCallHierarchyOutgoingCall {
	to: LSPCallHierarchyItem;
	fromRanges: LSPRange[];
}

export interface LSPTypeHierarchyItem {
	name: string;
	kind: number;
	uri: string;
	range: LSPRange;
	selectionRange: LSPRange;
	detail?: string;
	data?: unknown;
}

interface PendingRequest {
	resolve: (value: any) => void;
	reject: (error: Error) => void;
	method: string;
	timer: ReturnType<typeof setTimeout>;
}

class LSPResponseError extends Error {
	constructor(
		message: string,
		readonly code: number,
	) {
		super(message);
		this.name = "LSPResponseError";
	}
}

/** Type guard: is this a ReadableStream? */
function isReadableStream(
	x: ReadableStream<Uint8Array> | number | undefined,
): x is ReadableStream<Uint8Array> {
	return x !== undefined && typeof x !== "number";
}

/** Type guard: is this a FileSink (Bun's Writable stdin)? */
function isFileSink(
	x: unknown,
): x is { write: (chunk: string) => number | Promise<number> } {
	return (
		x !== null &&
		typeof x === "object" &&
		typeof (x as { write?: unknown }).write === "function"
	);
}

export class LSPClient extends EventEmitter {
	private process: Subprocess<"pipe", "pipe", "pipe"> | null = null;
	private buffer = Buffer.alloc(0);
	private messageId = 0;
	private pendingRequests = new Map<number, PendingRequest>();
	private diagnostics = new Map<string, LSPDiagnostic[]>();
	private documentVersions = new Map<string, number>();
	private nextDocumentVersion = 0;
	private callHierarchySupported = false;
	private workspaceFolders: Array<{ uri: string; name: string }> = [];
	private stopPromise: Promise<void> | null = null;
	private _isRunning = false;

	constructor(
		private lspPath: string,
		private requestTimeoutMs: number = 300_000,
	) {
		super();
	}

	async start(): Promise<void> {
		if (this.stopPromise) await this.stopPromise;
		// Bun.spawn with stdio:"pipe" returns a Subprocess<"pipe","pipe","pipe">.
		// stdin: FileSink, stdout/stderr: ReadableStream<Uint8Array>
		this.process = Bun.spawn([this.lspPath, "--stdio"], {
			stdin: "pipe",
			stdout: "pipe",
			stderr: "pipe",
			env: { ...process.env, RUST_BACKTRACE: "1" },
		}) as Subprocess<"pipe", "pipe", "pipe">;

		this._isRunning = true;

		// Read stdout asynchronously.
		this.readStdout();

		// Read stderr (best-effort logging).
		this.readStderr();

		// Bun.spawn uses `proc.exited` (Promise) instead of "exit" event.
		const child = this.process;
		child.exited.then((code) => {
			if (this.process === child) {
				this._isRunning = false;
				this.rejectAllPending(`LSP process exited with code ${code}`);
				this.emit("exit", code);
			}
		});
	}

	private async readStdout(): Promise<void> {
		if (!this.process?.stdout) return;
		if (!isReadableStream(this.process.stdout)) {
			console.warn("[LSPClient] stdout is not a ReadableStream");
			return;
		}
		const reader = this.process.stdout.getReader();
		try {
			while (true) {
				const { done, value } = await reader.read();
				if (done) break;
				this.handleData(Buffer.from(value));
			}
		} catch (e) {
			this.emit("error", e);
		}
	}

	private async readStderr(): Promise<void> {
		if (!this.process?.stderr) return;
		if (!isReadableStream(this.process.stderr)) return;
		const reader = this.process.stderr.getReader();
		const decoder = new TextDecoder();
		try {
			while (true) {
				const { done, value } = await reader.read();
				if (done) break;
				this.emit("log", decoder.decode(value));
			}
		} catch {
			// Ignore stderr read errors
		}
	}

	isRunning(): boolean {
		return this._isRunning;
	}

	stop(): Promise<void> {
		if (this.stopPromise) return this.stopPromise;
		if (!this.process) return Promise.resolve();
		this.stopPromise = this.stopProcess(this.process).finally(() => {
			this.stopPromise = null;
		});
		return this.stopPromise;
	}

	private async stopProcess(
		process: Subprocess<"pipe", "pipe", "pipe">,
	): Promise<void> {
		try {
			await this.sendRequest("shutdown", {}, 1000);
		} catch {
			// Ignore shutdown errors
		}

		this.sendNotification("exit", {});
		this._isRunning = false;
		this.rejectAllPending("LSP client stopped");
		this.process = null;
		process.kill();
		this.diagnostics.clear();
		this.documentVersions.clear();
		this.emit("closed");
		// Killing a process requests termination. Its file handles remain owned
		// until exited resolves, which matters when a workspace is removed on Windows.
		await process.exited;
	}

	private rejectAllPending(message: string): void {
		for (const [, req] of this.pendingRequests) {
			clearTimeout(req.timer);
			req.reject(new Error(message));
		}
		this.pendingRequests.clear();
	}

	async initialize(rootUri: string): Promise<any> {
		this.callHierarchySupported = false;
		this.workspaceFolders = [{ uri: rootUri, name: "st-workspace" }];
		const result = await this.sendRequest("initialize", {
			processId: process.pid,
			clientInfo: { name: "st-graph-rag-mcp", version: "3.0.0" },
			rootUri,
			workspaceFolders: this.workspaceFolders,
			capabilities: {
				textDocument: {
					documentSymbol: { dynamicRegistration: false },
					publishDiagnostics: {
						relatedInformation: false,
						versionSupport: true,
					},
					callHierarchy: { dynamicRegistration: false },
					typeHierarchy: { dynamicRegistration: false },
				},
				workspace: { workspaceFolders: true },
			},
		});
		const provider = result?.capabilities?.callHierarchyProvider;
		this.callHierarchySupported =
			provider === true ||
			(provider !== null &&
				typeof provider === "object" &&
				!Array.isArray(provider));
		return result;
	}

	async openDocument(uri: string, text: string): Promise<void> {
		const version = ++this.nextDocumentVersion;
		this.documentVersions.set(uri, version);
		this.diagnostics.delete(uri);
		this.sendNotification("textDocument/didOpen", {
			textDocument: {
				uri,
				languageId: "st",
				version,
				text,
			},
		});
	}

	async closeDocument(uri: string): Promise<void> {
		this.sendNotification("textDocument/didClose", {
			textDocument: { uri },
		});
		this.documentVersions.delete(uri);
		this.diagnostics.delete(uri);
		this.emit("documentClosed", uri);
	}

	async getWorkspaceSymbols(query: string): Promise<LSPSymbol[]> {
		return this.sendRequest("workspace/symbol", { query });
	}

	async getDocumentSymbols(
		uri: string,
		timeoutMs?: number,
	): Promise<LSPSymbol[]> {
		return this.sendRequest(
			"textDocument/documentSymbol",
			{
				textDocument: { uri },
			},
			timeoutMs,
		).then((symbols) => symbols ?? []);
	}

	async getReferences(
		uri: string,
		position: LSPPosition,
	): Promise<LSPReference[]> {
		return this.sendRequest("textDocument/references", {
			textDocument: { uri },
			position,
			context: { includeDeclaration: true },
		});
	}

	async getDefinition(uri: string, position: LSPPosition): Promise<any> {
		return this.sendRequest("textDocument/definition", {
			textDocument: { uri },
			position,
		});
	}

	async prepareCallHierarchy(
		uri: string,
		position: LSPPosition,
		timeoutMs?: number,
	): Promise<LSPCallHierarchyItem[]> {
		if (!this.callHierarchySupported) return [];
		return this.sendRequest(
			"textDocument/prepareCallHierarchy",
			{
				textDocument: { uri },
				position,
			},
			timeoutMs,
		).catch((error: unknown) => {
			if (error instanceof LSPResponseError && error.code === -32601) return [];
			throw error;
		});
	}

	async getCallHierarchyIncomingCalls(
		item: LSPCallHierarchyItem,
		timeoutMs?: number,
	): Promise<LSPCallHierarchyIncomingCall[]> {
		if (!this.callHierarchySupported) return [];
		return this.sendRequest(
			"callHierarchy/incomingCalls",
			{ item },
			timeoutMs,
		).catch((error: unknown) => {
			if (error instanceof LSPResponseError && error.code === -32601) return [];
			throw error;
		});
	}

	async getCallHierarchyOutgoingCalls(
		item: LSPCallHierarchyItem,
		timeoutMs?: number,
	): Promise<LSPCallHierarchyOutgoingCall[]> {
		if (!this.callHierarchySupported) return [];
		return this.sendRequest(
			"callHierarchy/outgoingCalls",
			{ item },
			timeoutMs,
		).catch((error: unknown) => {
			if (error instanceof LSPResponseError && error.code === -32601) return [];
			throw error;
		});
	}

	async prepareTypeHierarchy(
		uri: string,
		position: LSPPosition,
	): Promise<LSPTypeHierarchyItem[]> {
		return this.sendRequest("textDocument/prepareTypeHierarchy", {
			textDocument: { uri },
			position,
		}).catch(() => []);
	}

	async getTypeHierarchySupertypes(
		item: LSPTypeHierarchyItem,
	): Promise<LSPTypeHierarchyItem[]> {
		return this.sendRequest("typeHierarchy/supertypes", { item }).catch(
			() => [],
		);
	}

	async getTypeHierarchySubtypes(
		item: LSPTypeHierarchyItem,
	): Promise<LSPTypeHierarchyItem[]> {
		return this.sendRequest("typeHierarchy/subtypes", { item }).catch(() => []);
	}

	getDiagnostics(uri: string): LSPDiagnostic[] {
		return this.diagnostics.get(uri) || [];
	}

	hasReceivedDiagnostics(uri: string): boolean {
		return this.diagnostics.has(uri);
	}

	waitForDiagnostics(
		uri: string,
		timeoutMs = 1000,
	): Promise<LSPDiagnostic[] | undefined> {
		if (this.diagnostics.has(uri))
			return Promise.resolve(this.diagnostics.get(uri));
		const version = this.documentVersions.get(uri);
		if (version === undefined) return Promise.resolve(undefined);
		return new Promise((resolve) => {
			const finish = (diagnostics?: LSPDiagnostic[]) => {
				clearTimeout(timer);
				this.off("diagnostics", received);
				this.off("documentClosed", documentClosed);
				this.off("closed", closed);
				this.off("exit", closed);
				resolve(diagnostics);
			};
			const received = (receivedUri: string) => {
				if (receivedUri === uri) {
					finish(
						this.documentVersions.get(uri) === version
							? this.diagnostics.get(uri)
							: undefined,
					);
				}
			};
			const closed = () => finish();
			const documentClosed = (closedUri: string) => {
				if (closedUri === uri) finish();
			};
			const timer = setTimeout(closed, timeoutMs);
			this.on("diagnostics", received);
			this.on("documentClosed", documentClosed);
			this.on("closed", closed);
			this.on("exit", closed);
		});
	}

	private handleData(data: Buffer): void {
		this.buffer = Buffer.concat([this.buffer, data]);

		while (true) {
			const headerMatch = this.buffer
				.toString()
				.match(/^Content-Length: (\d+)\r\n\r\n/);
			if (!headerMatch) break;

			const contentLength = parseInt(headerMatch[1]);
			const headerEnd = headerMatch[0].length;

			if (this.buffer.length < headerEnd + contentLength) break;

			const content = this.buffer.subarray(
				headerEnd,
				headerEnd + contentLength,
			);
			this.buffer = this.buffer.subarray(headerEnd + contentLength);

			try {
				const response = JSON.parse(content.toString("utf8"));

				// Server requests have their own ID namespace. A registration request
				// can reuse the ID of an outstanding client request without answering it.
				if (
					typeof response.method === "string" &&
					(typeof response.id === "number" || typeof response.id === "string")
				) {
					this.handleServerRequest(response.id, response.method);
					continue;
				}

				if (
					response.method === "textDocument/publishDiagnostics" &&
					response.params
				) {
					const uri = response.params.uri;
					const version = this.documentVersions.get(uri);
					if (
						version === undefined ||
						(response.params.version !== undefined &&
							response.params.version !== version)
					)
						continue;
					this.diagnostics.set(uri, response.params.diagnostics || []);
					this.emit("diagnostics", uri, response.params.diagnostics);
				} else if (
					response.id !== undefined &&
					this.pendingRequests.has(response.id)
				) {
					const req = this.pendingRequests.get(response.id)!;
					clearTimeout(req.timer);
					this.pendingRequests.delete(response.id);

					if (response.error) {
						req.reject(
							new LSPResponseError(response.error.message, response.error.code),
						);
					} else {
						req.resolve(response.result);
					}
				}
			} catch (e) {
				this.emit("error", e);
			}
		}
	}

	private handleServerRequest(id: number | string, method: string): void {
		if (method === "workspace/workspaceFolders") {
			this.sendMessage({ jsonrpc: "2.0", id, result: this.workspaceFolders });
			return;
		}
		// Dynamic registration is not advertised or implemented by this client.
		// Reply explicitly: Trust LSP awaits registration before indexing its workspace.
		this.sendMessage({
			jsonrpc: "2.0",
			id,
			error: { code: -32601, message: `Unsupported server request: ${method}` },
		});
	}

	private sendRequest(
		method: string,
		params: any,
		timeoutMs = this.requestTimeoutMs,
	): Promise<any> {
		return new Promise((resolve, reject) => {
			const id = ++this.messageId;

			const timer = setTimeout(() => {
				if (this.pendingRequests.has(id)) {
					this.pendingRequests.delete(id);
					this.sendNotification("$/cancelRequest", { id });
					reject(
						new Error(`LSP request '${method}' timed out after ${timeoutMs}ms`),
					);
				}
			}, timeoutMs);

			this.pendingRequests.set(id, { resolve, reject, method, timer });

			const msg = { jsonrpc: "2.0", id, method, params };
			const content = JSON.stringify(msg);
			const header = `Content-Length: ${Buffer.byteLength(content, "utf8")}\r\n\r\n`;

			if (!this.process?.stdin || !this._isRunning) {
				clearTimeout(timer);
				this.pendingRequests.delete(id);
				reject(new Error("LSP process not started or not running"));
				return;
			}

			// Bun FileSink.write() accepts string; returns number or Promise<number>.
			const stdin = this.process.stdin;
			if (!isFileSink(stdin)) {
				clearTimeout(timer);
				this.pendingRequests.delete(id);
				reject(new Error("LSP stdin is not a writable sink"));
				return;
			}

			try {
				const result = stdin.write(header + content);
				if (result instanceof Promise) {
					result.catch((err: unknown) => {
						clearTimeout(timer);
						this.pendingRequests.delete(id);
						reject(err instanceof Error ? err : new Error(String(err)));
					});
				}
			} catch (err) {
				clearTimeout(timer);
				this.pendingRequests.delete(id);
				reject(err instanceof Error ? err : new Error(String(err)));
			}
		});
	}

	sendNotification(method: string, params: any): void {
		this.sendMessage({ jsonrpc: "2.0", method, params });
	}

	private sendMessage(message: object): void {
		const content = JSON.stringify(message);
		const header = `Content-Length: ${Buffer.byteLength(content, "utf8")}\r\n\r\n`;

		if (!this.process?.stdin) return;
		const stdin = this.process.stdin;
		if (!isFileSink(stdin)) return;
		try {
			const written = stdin.write(header + content);
			if (written instanceof Promise) void written.catch(() => {});
		} catch {
			// The corresponding request or process exit reports failed transport.
		}
	}
}
