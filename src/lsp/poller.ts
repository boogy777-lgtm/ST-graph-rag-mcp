import type { LSPClient, LSPSymbol } from "./client";

export interface PollerOptions {
	readonly maxWaitMs: number;
	readonly initialDelayMs: number;
	readonly backoffMultiplier: number;
	readonly maxDelayMs: number;
	readonly stableCount: number;
}

export interface DocumentSnapshot {
	iterations: number;
	symbols: LSPSymbol[];
}

const DEFAULT_OPTIONS: PollerOptions = Object.freeze({
	maxWaitMs: 5000,
	initialDelayMs: 50,
	backoffMultiplier: 1.5,
	maxDelayMs: 800,
	stableCount: 2,
});

export class LSPReadyPoller {
	constructor(
		private readonly client: Pick<
			LSPClient,
			"getDocumentSymbols" | "hasReceivedDiagnostics"
		>,
		private readonly options: PollerOptions = DEFAULT_OPTIONS,
	) {}

	async waitForDocumentReady(
		uri: string,
		signal?: AbortSignal,
	): Promise<number> {
		return (await this.waitForDocumentSnapshot(uri, signal)).iterations;
	}

	async waitForDocumentSnapshot(
		uri: string,
		signal?: AbortSignal,
	): Promise<DocumentSnapshot> {
		const deadline = Date.now() + this.options.maxWaitMs;
		let delay = this.options.initialDelayMs;
		let stable = 0;
		let lastResult: string | null = null;
		let iterations = 0;
		while (Date.now() < deadline) {
			if (signal?.aborted)
				throw new LSPTimeoutError(`Polling aborted for ${uri}`);
			iterations++;
			try {
				const symbols = await this.client.getDocumentSymbols(
					uri,
					Math.max(1, deadline - Date.now()),
				);
				if (signal?.aborted)
					throw new LSPTimeoutError(`Polling aborted for ${uri}`);
				const ready =
					symbols.length > 0 || this.client.hasReceivedDiagnostics(uri);
				const fingerprint = ready ? JSON.stringify(symbols) : null;
				stable = ready ? (fingerprint === lastResult ? stable + 1 : 1) : 0;
				lastResult = fingerprint;
				if (stable >= this.options.stableCount) return { iterations, symbols };
			} catch {
				stable = 0;
				lastResult = null;
			}
			const remaining = deadline - Date.now();
			if (remaining <= 0) break;
			await new Promise((resolve) =>
				setTimeout(resolve, Math.min(delay, remaining)),
			);
			delay = Math.min(
				delay * this.options.backoffMultiplier,
				this.options.maxDelayMs,
			);
		}
		throw new LSPTimeoutError(
			`Document ${uri} not ready after ${this.options.maxWaitMs}ms (${iterations} iterations)`,
		);
	}
}

export class LSPTimeoutError extends Error {
	constructor(message: string) {
		super(message);
		this.name = "LSPTimeoutError";
	}
}
