import { afterEach, expect, test } from "bun:test";
import { mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { pathToFileURL } from "node:url";
import { LSPClient, LSPReadyPoller, LSPTimeoutError, type LSPDiagnostic, type LSPSymbol, type PollerOptions } from "../src/lsp/index.js";
import { collectCallReferences, collectDiagnostics, parseStage, saveDiagnostics } from "../src/st/pipeline/index.js";
import { STSQLiteManager } from "../src/st/index.js";

type Message = { id?: number | string; method?: string; params?: Record<string, any>; result?: unknown; error?: unknown };
type Transport = {
	handleData(data: Buffer): void;
	process: { stdin: { write(data: string): number | Promise<number> }; kill(): void; exited: Promise<number> } | null;
	_isRunning: boolean;
	pendingRequests: Map<number, unknown>;
};

const disposals: Array<() => void | Promise<void>> = [];
afterEach(async () => {
	for (const dispose of disposals.splice(0).reverse()) await dispose();
});

function transport({ autoExit = true }: { autoExit?: boolean } = {}) {
	const client = new LSPClient("unused-test-lsp", 100);
	const raw = client as unknown as Transport;
	const sent: Message[] = [];
	let killed = false;
	let resolveExit!: (code: number) => void;
	let observeKill!: () => void;
	const exited = new Promise<number>((resolve) => { resolveExit = resolve; });
	const whenKilled = new Promise<void>((resolve) => { observeKill = resolve; });
	const receive = (message: Message) => {
		const json = JSON.stringify({ jsonrpc: "2.0", ...message });
		raw.handleData(Buffer.from(`Content-Length: ${Buffer.byteLength(json)}\r\n\r\n${json}`));
	};
	raw.process = {
		stdin: {
			write(data) {
				const message = JSON.parse(data.slice(data.indexOf("\r\n\r\n") + 4));
				sent.push(message);
				if (message.method === "shutdown") queueMicrotask(() => receive({ id: message.id, result: null }));
				return data.length;
			},
		},
		kill() { killed = true; observeKill(); if (autoExit) resolveExit(0); },
		exited,
	};
	raw._isRunning = true;
	disposals.push(async () => { resolveExit(0); await client.stop(); });
	const publish = (uri: string, diagnostics: LSPDiagnostic[], version?: number) => receive({
		method: "textDocument/publishDiagnostics", params: { uri, diagnostics, ...(version === undefined ? {} : { version }) },
	});
	const version = () => sent.findLast((message) => message.method === "textDocument/didOpen")!.params!.textDocument.version as number;
	const initialize = async (capabilities: Record<string, unknown> = {}) => {
		const pending = client.initialize("file:///workspace");
		const id = sent.findLast((message) => message.method === "initialize")!.id!;
		receive({ id, result: { capabilities } });
		return pending;
	};
	return { client, raw, sent, receive, publish, version, initialize, killed: () => killed, whenKilled, exit: () => resolveExit(0) };
}

const uri = "file:///workspace/FB_Test.st";
const diagnostic: LSPDiagnostic = {
	range: { start: { line: 2, character: 4 }, end: { line: 2, character: 5 } },
	severity: 1,
	message: "Unknown identifier",
	code: "E001",
	source: "trust-lsp",
};
const symbol: LSPSymbol = {
	name: "FB_Test", kind: 5,
	range: { start: { line: 0, character: 15 }, end: { line: 2, character: 0 } },
};
const options: PollerOptions = { maxWaitMs: 40, initialDelayMs: 1, backoffMultiplier: 1, maxDelayMs: 1, stableCount: 2 };

test("an explicit empty diagnostic publication is a completed result", async () => {
	const t = transport();
	await t.client.openDocument(uri, "FUNCTION_BLOCK FB_Test\nEND_FUNCTION_BLOCK");
	expect(t.client.hasReceivedDiagnostics(uri)).toBe(false);
	const waiting = t.client.waitForDiagnostics(uri, 100);
	t.publish(uri, [], t.version());
	expect(await waiting).toEqual([]);
	expect(t.client.hasReceivedDiagnostics(uri)).toBe(true);
	expect(t.client.listenerCount("diagnostics")).toBe(0);
	expect(await collectDiagnostics(t.client, uri, "/workspace/FB_Test.st")).toEqual([]);
});

test("reopen invalidates old diagnostics and rejects versioned stale or closed-document publications", async () => {
	const t = transport();
	await t.client.openDocument(uri, "old");
	const old = t.version();
	t.publish(uri, [diagnostic], old);
	expect(t.client.getDiagnostics(uri)).toHaveLength(1);
	await t.client.closeDocument(uri);
	t.publish(uri, [diagnostic], old);
	expect(t.client.hasReceivedDiagnostics(uri)).toBe(false);
	await t.client.openDocument(uri, "new");
	const current = t.version();
	expect(current).toBeGreaterThan(old);
	t.publish(uri, [diagnostic], old);
	expect(t.client.hasReceivedDiagnostics(uri)).toBe(false);
	t.publish(uri, [], current);
	expect(await t.client.waitForDiagnostics(uri)).toEqual([]);
	await t.client.closeDocument(uri);
	t.publish(uri, [diagnostic], current);
	expect(t.client.getDiagnostics(uri)).toEqual([]);
});

test("a diagnostic waiter does not return the next opening's diagnostics", async () => {
	const t = transport();
	await t.client.openDocument(uri, "old");
	const pending = t.client.waitForDiagnostics(uri, 100);
	await t.client.openDocument(uri, "new");
	t.publish(uri, [diagnostic], t.version());
	expect(await pending).toBeUndefined();
	expect(await t.client.waitForDiagnostics(uri)).toEqual([diagnostic]);
	expect(t.client.listenerCount("diagnostics")).toBe(0);
});

test("versionless diagnostics are accepted for an open document and cleared on the next open", async () => {
	const t = transport();
	await t.client.openDocument(uri, "old");
	t.publish(uri, [diagnostic]);
	expect(await t.client.waitForDiagnostics(uri)).toEqual([diagnostic]);
	await t.client.closeDocument(uri);
	await t.client.openDocument(uri, "new");
	expect(t.client.hasReceivedDiagnostics(uri)).toBe(false);
	t.publish(uri, []);
	expect(await t.client.waitForDiagnostics(uri)).toEqual([]);
});

test("closing a document resolves its pending diagnostic waiter and removes listeners", async () => {
	const t = transport();
	await t.client.openDocument(uri, "source");
	const pending = t.client.waitForDiagnostics(uri, 1000);
	await t.client.closeDocument(uri);
	expect(await pending).toBeUndefined();
	expect(t.client.listenerCount("diagnostics")).toBe(0);
	expect(t.client.listenerCount("documentClosed")).toBe(0);
	expect(t.client.listenerCount("closed")).toBe(0);
	expect(t.client.listenerCount("exit")).toBe(0);
});

test("request timeout cancels its request, clears bookkeeping and ignores late replies", async () => {
	const t = transport();
	const request = t.client.getDocumentSymbols(uri, 5);
	const id = t.sent.find((message) => message.method === "textDocument/documentSymbol")!.id!;
	await expect(request).rejects.toThrow("timed out");
	expect(t.raw.pendingRequests.size).toBe(0);
	expect(t.sent.some((message) => message.method === "$/cancelRequest" && message.params?.id === id)).toBe(true);
	t.receive({ id, result: [symbol] });
	expect(t.raw.pendingRequests.size).toBe(0);
	const next = t.client.getDocumentSymbols(uri, 100);
	const nextId = t.sent.findLast((message) => message.method === "textDocument/documentSymbol")!.id!;
	t.receive({ id: nextId, result: [symbol] });
	expect(await next).toEqual([symbol]);
});

test("shutdown rejects outstanding requests and diagnostic waits rather than abandoning promises", async () => {
	const t = transport();
	await t.client.openDocument(uri, "source");
	const request = t.client.getDocumentSymbols(uri, 1000);
	const rejected = request.then(() => "resolved", (error: Error) => error.message);
	const diagnostics = t.client.waitForDiagnostics(uri, 1000);
	await t.client.stop();
	expect(await rejected).toBe("LSP client stopped");
	expect(await diagnostics).toBeUndefined();
	expect(t.raw.pendingRequests.size).toBe(0);
	expect(t.client.hasReceivedDiagnostics(uri)).toBe(false);
	expect(t.killed()).toBe(true);
});

test("concurrent shutdown callers wait for actual child exit before releasing ownership", async () => {
	const t = transport({ autoExit: false });
	let finished = false;
	const stopping = t.client.stop().then(() => { finished = true; });
	await t.whenKilled;
	expect(finished).toBe(false);
	let repeatedFinished = false;
	const repeated = t.client.stop().then(() => { repeatedFinished = true; });
	await Promise.resolve();
	expect(repeatedFinished).toBe(false);
	t.exit();
	await Promise.all([stopping, repeated]);
	expect(finished).toBe(true);
	expect(repeatedFinished).toBe(true);
	expect(t.sent.filter((message) => message.method === "shutdown")).toHaveLength(1);
});

test("stable symbols are reused by parseStage without a third request", async () => {
	let reads = 0;
	const client = {
		getDocumentSymbols: async () => { reads++; return [symbol]; },
		hasReceivedDiagnostics: () => false,
	};
	const snapshot = await new LSPReadyPoller(client, options).waitForDocumentSnapshot(uri);
	expect(reads).toBe(2);
	expect(snapshot.iterations).toBe(2);
	const parsed = await parseStage(client as LSPClient, uri, "/workspace/FB_Test.st", [], snapshot.symbols);
	expect(reads).toBe(2);
	expect(parsed.entities.map((entity) => entity.name)).toEqual(["FB_Test"]);
});

test("changing symbols must become stable before the snapshot is accepted", async () => {
	let reads = 0;
	const changed = { ...symbol, name: "FB_New" };
	const client = {
		getDocumentSymbols: async () => ++reads === 1 ? [symbol] : [changed],
		hasReceivedDiagnostics: () => false,
	};
	const result = await new LSPReadyPoller(client, options).waitForDocumentSnapshot(uri);
	expect(result.iterations).toBe(3);
	expect(result.symbols).toEqual([changed]);
});

test("empty symbols can be ready after an explicit diagnostic publication", async () => {
	let received = false;
	let reads = 0;
	const client = {
		getDocumentSymbols: async () => { if (++reads === 2) received = true; return []; },
		hasReceivedDiagnostics: () => received,
	};
	const result = await new LSPReadyPoller(client, options).waitForDocumentSnapshot(uri);
	expect(result.iterations).toBe(3);
	expect(result.symbols).toEqual([]);
});

test("empty or failed symbol requests without readiness evidence time out", async () => {
	const client = { getDocumentSymbols: async () => [], hasReceivedDiagnostics: () => false };
	await expect(new LSPReadyPoller(client, { ...options, maxWaitMs: 5 }).waitForDocumentSnapshot(uri)).rejects.toBeInstanceOf(LSPTimeoutError);
	const failed = { getDocumentSymbols: async (): Promise<LSPSymbol[]> => { throw new Error("server unavailable"); }, hasReceivedDiagnostics: () => false };
	await expect(new LSPReadyPoller(failed, { ...options, maxWaitMs: 5 }).waitForDocumentSnapshot(uri)).rejects.toBeInstanceOf(LSPTimeoutError);
});

test("an aborted readiness wait does not return a symbol snapshot", async () => {
	const abort = new AbortController();
	abort.abort();
	let reads = 0;
	const client = { getDocumentSymbols: async () => { reads++; return [symbol]; }, hasReceivedDiagnostics: () => false };
	await expect(new LSPReadyPoller(client, options).waitForDocumentSnapshot(uri, abort.signal)).rejects.toBeInstanceOf(LSPTimeoutError);
	expect(reads).toBe(0);
});

test("empty diagnostics clear old rows, but a missing publication preserves previous diagnostics", async () => {
	const t = transport();
	const dir = mkdtempSync(join(tmpdir(), "st-diagnostics-"));
	const path = join(dir, "FB_Test.st");
	const documentUri = pathToFileURL(path).href;
	const manager = new STSQLiteManager(join(dir, "test.db"));
	manager.initialize();
	disposals.push(() => { manager.close(); rmSync(dir, { recursive: true, force: true }); });
	await t.client.openDocument(documentUri, "bad");
	t.publish(documentUri, [diagnostic], t.version());
	await saveDiagnostics(t.client, documentUri, path, manager);
	expect(manager.getDiagnosticsByFile(path)).toHaveLength(1);
	await t.client.closeDocument(documentUri);
	await t.client.openDocument(documentUri, "fixed");
	t.publish(documentUri, [], t.version());
	await saveDiagnostics(t.client, documentUri, path, manager);
	expect(manager.getDiagnosticsByFile(path)).toEqual([]);
	await t.client.closeDocument(documentUri);
	await t.client.openDocument(documentUri, "bad again");
	t.publish(documentUri, [diagnostic], t.version());
	await saveDiagnostics(t.client, documentUri, path, manager);
	const previous = manager.getDiagnosticsByFile(path);
	await t.client.closeDocument(documentUri);
	await expect(saveDiagnostics(t.client, documentUri, path, manager)).rejects.toThrow("not published");
	expect(manager.getDiagnosticsByFile(path)).toEqual(previous);
});

test("asynchronous notification write failures do not leave unhandled rejections", async () => {
	const t = transport();
	t.raw.process!.stdin.write = () => Promise.reject(new Error("pipe closed"));
	await t.client.openDocument(uri, "source");
	await new Promise((done) => setTimeout(done, 0));
	expect(t.client.hasReceivedDiagnostics(uri)).toBe(false);
	await expect(t.client.getDocumentSymbols(uri, 100)).rejects.toThrow("pipe closed");
	expect(t.raw.pendingRequests.size).toBe(0);
	await t.client.stop();
});

test("optional call hierarchy falls back only for unsupported methods, not timeouts or server failures", async () => {
	const t = transport();
	await t.initialize({ callHierarchyProvider: true });
	const unsupported = t.client.prepareCallHierarchy(uri, { line: 0, character: 15 }, 100);
	const unsupportedId = t.sent.findLast((message) => message.method === "textDocument/prepareCallHierarchy")!.id!;
	t.receive({ id: unsupportedId, error: { code: -32601, message: "Method not found" } });
	expect(await unsupported).toEqual([]);
	await expect(t.client.prepareCallHierarchy(uri, { line: 0, character: 15 }, 5)).rejects.toThrow("timed out");
	const failed = t.client.prepareCallHierarchy(uri, { line: 0, character: 15 }, 100);
	const failedId = t.sent.findLast((message) => message.method === "textDocument/prepareCallHierarchy")!.id!;
	t.receive({ id: failedId, error: { code: -32603, message: "semantic engine failed" } });
	await expect(failed).rejects.toThrow("semantic engine failed");
	const item = { name: "FB_Test", kind: 5, uri, range: symbol.range!, selectionRange: symbol.range! };
	await expect(t.client.getCallHierarchyOutgoingCalls(item, 5)).rejects.toThrow("timed out");
	await expect(t.client.getCallHierarchyIncomingCalls(item, 5)).rejects.toThrow("timed out");
	expect(t.raw.pendingRequests.size).toBe(0);
});

test("absent or false call hierarchy capabilities preserve source candidates without sending optional requests", async () => {
	const t = transport();
	for (const capabilities of [{}, { callHierarchyProvider: false }]) {
		await t.initialize(capabilities);
		const references = await collectCallReferences(t.client, uri,
			"PROGRAM Main\nLater();\nEND_PROGRAM\n", [{
				id: "caller", name: "Main", pou_type: "PROGRAM", file_path: "/caller.st",
				start_line: 1, end_line: 3, created_at: 0, updated_at: 0,
			}], [], "/caller.st");
		expect(references.map((reference) => reference.target_name)).toEqual(["Later"]);
		expect(references[0].metadata).toContain("source_candidate");
		const item = { name: "Main", kind: 12, uri, range: symbol.range!, selectionRange: symbol.range! };
		expect(await t.client.getCallHierarchyOutgoingCalls(item)).toEqual([]);
		expect(await t.client.getCallHierarchyIncomingCalls(item)).toEqual([]);
	}
	expect(t.sent.filter((message) => message.method !== "initialize")).toEqual([]);
	expect(t.raw.pendingRequests.size).toBe(0);
});

test("boolean and options-object call hierarchy capabilities are negotiated anew on initialization", async () => {
	const t = transport();
	const item = { name: "Main", kind: 12, uri, range: symbol.range!, selectionRange: symbol.range! };
	for (const provider of [true, {}]) {
		await t.initialize({ callHierarchyProvider: provider });
		const pending = t.client.prepareCallHierarchy(uri, { line: 0, character: 8 });
		const request = t.sent.findLast((message) => message.method === "textDocument/prepareCallHierarchy")!;
		t.receive({ id: request.id, result: [item] });
		expect(await pending).toEqual([item]);
	}
	await t.initialize();
	const before = t.sent.length;
	expect(await t.client.prepareCallHierarchy(uri, { line: 0, character: 8 })).toEqual([]);
	expect(t.sent).toHaveLength(before);
});

test("bidirectional initialization rejects unsupported dynamic registration and releases hierarchy startup", async () => {
	const t = transport();
	const originalWrite = t.raw.process!.stdin.write;
	const item = { name: "Main", kind: 12, uri, range: symbol.range!, selectionRange: symbol.range! };
	let ready = false;
	let hierarchyId: number | string | undefined;
	const completeHierarchy = () => {
		if (ready && hierarchyId !== undefined) t.receive({ id: hierarchyId, result: [item] });
	};
	t.raw.process!.stdin.write = (data) => {
		const written = originalWrite(data);
		const message: Message = JSON.parse(data.slice(data.indexOf("\r\n\r\n") + 4));
		if (message.method === "initialized") {
			queueMicrotask(() => t.receive({ id: 0, method: "client/registerCapability", params: {
				registrations: [{ id: "watchers", method: "workspace/didChangeWatchedFiles" }],
			} }));
		} else if (message.id === 0 && message.error) {
			queueMicrotask(() => t.receive({ id: "type-registration", method: "client/registerCapability", params: {
				registrations: [{ id: "type-hierarchy", method: "textDocument/prepareTypeHierarchy" }],
			} }));
		} else if (message.id === "type-registration" && message.error) {
			ready = true;
			queueMicrotask(completeHierarchy);
		} else if (message.method === "textDocument/prepareCallHierarchy") {
			hierarchyId = message.id;
			queueMicrotask(completeHierarchy);
		}
		return written;
	};
	await t.initialize({ callHierarchyProvider: true });
	t.client.sendNotification("initialized", {});
	expect(await t.client.prepareCallHierarchy(uri, { line: 0, character: 8 }, 1000)).toEqual([item]);
	expect(ready).toBe(true);
	for (const id of [0, "type-registration"]) {
		expect(t.sent.find((message) => message.id === id && !message.method)?.error).toMatchObject({ code: -32601 });
	}
	expect(t.raw.pendingRequests.size).toBe(0);
});

test("server request IDs cannot consume client responses and advertised workspace folders are returned", async () => {
	const t = transport();
	await t.initialize();
	const pending = t.client.getDocumentSymbols(uri, 1000);
	const id = t.sent.findLast((message) => message.method === "textDocument/documentSymbol")!.id!;
	t.receive({ id, method: "client/registerCapability", params: { registrations: [] } });
	expect(t.raw.pendingRequests.size).toBe(1);
	expect(t.sent.at(-1)).toMatchObject({ id, error: { code: -32601 } });
	t.receive({ id, result: [symbol] });
	expect(await pending).toEqual([symbol]);
	t.receive({ id: "folders", method: "workspace/workspaceFolders" });
	expect(t.sent.at(-1)).toMatchObject({ id: "folders", result: [{ uri: "file:///workspace", name: "st-workspace" }] });
	t.receive({ id: "unimplemented", method: "workspace/applyEdit", params: { edit: {} } });
	expect(t.sent.at(-1)).toMatchObject({ id: "unimplemented", error: { code: -32601 } });
	expect(t.raw.pendingRequests.size).toBe(0);
});
