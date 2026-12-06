import { afterEach, expect, test } from "bun:test";
import { createHash } from "node:crypto";
import { mkdtempSync, mkdirSync, rmSync, unlinkSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { basename, join, resolve } from "node:path";
import { pathToFileURL } from "node:url";
import { WorkspaceManager } from "../src/mcp/workspace-manager.js";
import { BatchIndexer, STIndexer, type STPOU, type STSQLiteManager } from "../src/st/index.js";
import type { PrepareResult } from "../src/st/pipeline/index.js";

const disposals: Array<() => Promise<void>> = [];
afterEach(async () => {
	for (const dispose of disposals.splice(0).reverse()) await dispose();
});

function deferred() {
	let resolve!: () => void;
	const promise = new Promise<void>((done) => { resolve = done; });
	return { promise, resolve };
}

function put(dir: string, name: string, content = `FUNCTION_BLOCK ${name}\nEND_FUNCTION_BLOCK\n`) {
	const path = join(dir, `${name}.st`);
	writeFileSync(path, content);
	return path;
}

function persist(manager: STSQLiteManager, path: string, content: string, name: string) {
	const now = Date.now();
	const pou: STPOU = {
		id: `st:${path}:${name}`,
		name,
		pou_type: "FUNCTION_BLOCK",
		file_path: path,
		start_line: 1,
		end_line: 2,
		created_at: now,
		updated_at: now,
	};
	manager.bulkInsertFileData(path, createHash("sha256").update(content).digest("hex"), [pou], [], [], [], [], []);
}

class ControlledIndexer extends STIndexer {
	calls: string[] = [];
	sources: string[] = [];
	active = 0;
	maxActive = 0;
	fail = new Set<string>();
	beforePersist?: (path: string) => Promise<void>;

	protected override async indexPreparedFile(prepared: PrepareResult) {
		this.active++;
		this.maxActive = Math.max(this.maxActive, this.active);
		this.calls.push(prepared.filePath);
		this.sources.push(prepared.originalContent);
		try {
			await this.beforePersist?.(prepared.filePath);
			if (this.fail.has(prepared.filePath)) throw new Error("controlled failure");
			const name = prepared.originalContent.match(/FUNCTION_BLOCK\s+(\w+)/)?.[1] ?? basename(prepared.filePath);
			persist(this.getSQLiteManager()!, prepared.filePath, prepared.originalContent, name);
			return { entityCount: 1, edgeCount: 0 };
		} finally {
			this.active--;
		}
	}
}

async function fixture() {
	const dir = mkdtempSync(join(tmpdir(), "st-lifecycle-"));
	const indexer = new ControlledIndexer("missing-lsp-for-isolated-tests", dir);
	await indexer.start();
	disposals.push(async () => { await indexer.stop(); rmSync(dir, { recursive: true, force: true }); });
	return { dir, indexer, manager: indexer.getSQLiteManager()! };
}

async function waitBatch(batch: BatchIndexer, id: string) {
	for (let i = 0; i < 200; i++) {
		const status = batch.getSessionStatus(id)!;
		if (status.status !== "running" && status.status !== "idle") return status;
		await new Promise((done) => setTimeout(done, 2));
	}
	throw new Error("Batch did not finish");
}

test("an unchanged index uses the persisted version without starting LSP or writing graph rows", async () => {
	const dir = mkdtempSync(join(tmpdir(), "st-noop-"));
	const indexer = new STIndexer("this-executable-does-not-exist", dir);
	await indexer.start();
	disposals.push(async () => { await indexer.stop(); rmSync(dir, { recursive: true, force: true }); });
	const path = put(dir, "FB_Ready");
	const manager = indexer.getSQLiteManager()!;
	persist(manager, path, "FUNCTION_BLOCK FB_Ready\nEND_FUNCTION_BLOCK\n", "FB_Ready");
	const changes = () => manager.getDb().query("SELECT total_changes() AS count").get().count;
	const before = changes();
	const result = await indexer.indexAll();
	expect(result.skippedFiles).toBe(1);
	expect(result.indexedFiles).toBe(0);
	expect(result.errors).toBe(0);
	expect(changes()).toBe(before);
});

test("reset and all force modes reindex unchanged files without stale memory hashes", async () => {
	const { dir, indexer, manager } = await fixture();
	put(dir, "FB_A");
	expect((await indexer.indexAll()).indexedFiles).toBe(1);
	expect((await indexer.indexAll()).skippedFiles).toBe(1);
	await indexer.resetGraph();
	expect(manager.getAllPOUs()).toHaveLength(0);
	expect((await indexer.indexAll()).indexedFiles).toBe(1);
	expect((await indexer.indexAll({ incremental: false })).indexedFiles).toBe(1);
	expect((await indexer.indexAll({ forceReindex: true })).indexedFiles).toBe(1);
	const batch = new BatchIndexer(dir, indexer);
	disposals.push(() => batch.cleanup());
	const reset = await batch.startSession({ reset: true });
	const resetResult = await waitBatch(batch, reset.sessionId);
	expect(resetResult.status).toBe("completed");
	expect(resetResult.result?.indexedFiles).toBe(1);
	expect(manager.getAllPOUs()).toHaveLength(1);
	const full = await batch.startSession({ fullScan: true });
	expect((await waitBatch(batch, full.sessionId)).result?.indexedFiles).toBe(1);
});

test("single, full, partial and reset operations serialize; a rejected job releases the queue", async () => {
	const { dir, indexer, manager } = await fixture();
	const a = put(dir, "FB_A");
	const b = put(dir, "FB_B");
	const entered = deferred();
	const release = deferred();
	indexer.beforePersist = async (path) => {
		if (path === a) { entered.resolve(); await release.promise; }
	};
	const first = indexer.indexFile(a);
	await entered.promise;
	const second = indexer.indexFiles([b]);
	const reset = indexer.resetGraph();
	const last = indexer.indexAll();
	expect(indexer.calls).toEqual([a]);
	expect(manager.getAllPOUs()).toHaveLength(0);
	release.resolve();
	await Promise.all([first, second, reset, last]);
	expect(indexer.maxActive).toBe(1);
	expect(indexer.calls).toEqual([a, b, a, b]);
	expect(manager.getAllPOUs()).toHaveLength(2);
	const rejection = indexer.indexFiles([a], { maxFilesPerBatch: 0 });
	const following = indexer.indexFiles([a], { forceReindex: true });
	await expect(rejection).rejects.toThrow("positive integer");
	expect((await following).indexedFiles).toBe(1);
});

test("batch holds the mutation queue across files so reset cannot split a session", async () => {
	const { dir, indexer, manager } = await fixture();
	const a = put(dir, "FB_A");
	const b = put(dir, "FB_B");
	const entered = deferred();
	const release = deferred();
	indexer.beforePersist = async (path) => {
		if (path === a) { entered.resolve(); await release.promise; }
	};
	const batch = new BatchIndexer(dir, indexer);
	disposals.push(() => batch.cleanup());
	const session = await batch.startSession({ maxFilesPerBatch: 1 });
	await entered.promise;
	const reset = indexer.resetGraph();
	release.resolve();
	await reset;
	expect(indexer.calls).toEqual([a, b]);
	expect(manager.getAllPOUs()).toHaveLength(0);
	expect((await waitBatch(batch, session.sessionId)).result?.indexedFiles).toBe(2);
});

test("failed files are reported and retried; subsequent files remain usable", async () => {
	const { dir, indexer, manager } = await fixture();
	const a = put(dir, "FB_A");
	const b = put(dir, "FB_B");
	indexer.fail.add(a);
	const failed = await indexer.indexAll();
	expect(failed.errors).toBe(1);
	expect(failed.failedFiles).toEqual([{ file: "FB_A.st", error: "controlled failure" }]);
	expect(failed.indexedFiles).toBe(1);
	expect(manager.getFileByPath(a)).toBeUndefined();
	expect(manager.getFileByPath(b)).toBeDefined();
	indexer.fail.clear();
	const retry = await indexer.indexAll();
	expect(retry.indexedFiles).toBe(1);
	expect(retry.skippedFiles).toBe(1);
	expect(retry.errors).toBe(0);
});

test("one source snapshot is persisted and a concurrent edit is seen on the next pass", async () => {
	const { dir, indexer, manager } = await fixture();
	const old = "FUNCTION_BLOCK FB_Old\nEND_FUNCTION_BLOCK\n";
	const latest = "FUNCTION_BLOCK FB_New\nEND_FUNCTION_BLOCK\n";
	const a = put(dir, "file", old);
	indexer.beforePersist = async () => { writeFileSync(a, latest); };
	await indexer.indexAll();
	expect(indexer.sources).toEqual([old]);
	expect(manager.getFileByPath(a)?.hash).toBe(createHash("sha256").update(old).digest("hex"));
	indexer.beforePersist = undefined;
	expect((await indexer.indexAll()).indexedFiles).toBe(1);
	expect(indexer.sources).toEqual([old, latest]);
	expect(manager.getPOUByNameExact("FB_Old")).toBeUndefined();
	expect(manager.getPOUByNameExact("FB_New")).toBeDefined();
});

test("full and batch indexing remove deleted files; scanners share extensions and exclusions", async () => {
	const { dir, indexer, manager } = await fixture();
	const a = put(dir, "FB_Combine");
	const pou = join(dir, "FB_Upper.POU");
	writeFileSync(pou, "FUNCTION_BLOCK FB_Upper\nEND_FUNCTION_BLOCK\n");
	mkdirSync(join(dir, "node_modules"));
	put(join(dir, "node_modules"), "FB_Excluded");
	expect((await indexer.indexAll()).indexedFiles).toBe(2);
	unlinkSync(a);
	expect((await indexer.indexAll()).removedFiles).toEqual([a]);
	expect(manager.getAllPOUs()).toHaveLength(1);
	unlinkSync(pou);
	const batch = new BatchIndexer(dir, indexer);
	disposals.push(() => batch.cleanup());
	const session = await batch.startSession({});
	const result = await waitBatch(batch, session.sessionId);
	expect(result.result?.removedFiles).toEqual([pou]);
	expect(manager.getAllPOUs()).toHaveLength(0);
});

test("aborting a queued reset session leaves existing data intact and cleanup drains active work", async () => {
	const { dir, indexer, manager } = await fixture();
	const a = put(dir, "FB_A");
	await indexer.indexAll();
	const entered = deferred();
	const release = deferred();
	indexer.beforePersist = async () => { entered.resolve(); await release.promise; };
	const active = indexer.indexFiles([a], { forceReindex: true });
	await entered.promise;
	const batch = new BatchIndexer(dir, indexer);
	const queued = await batch.startSession({ reset: true });
	batch.abortSession(queued.sessionId);
	let drained = false;
	const cleanup = batch.cleanup().then(() => { drained = true; });
	await Promise.resolve();
	expect(drained).toBe(false);
	release.resolve();
	await Promise.all([active, cleanup]);
	expect(manager.getAllPOUs()).toHaveLength(1);
	expect(indexer.calls).toHaveLength(2);
});

test("workspace factory shares one indexer and database under concurrent creation and closes cold contexts", async () => {
	const dir = mkdtempSync(join(tmpdir(), "st-workspaces-"));
	let constructions = 0;
	const workspaces = new WorkspaceManager((path, workspace, manager, hooks) => {
		constructions++;
		return new ControlledIndexer(path, workspace, undefined, hooks, manager);
	});
	disposals.push(async () => { await workspaces.shutdownAll(); rmSync(dir, { recursive: true, force: true }); });
	const cold = workspaces.getSQLiteManager(dir)!;
	const [a, b] = await Promise.all([
		workspaces.getOrCreateIndexer(dir, "unused-lsp"),
		workspaces.getOrCreateIndexer(dir, "unused-lsp"),
	]);
	expect(a).toBe(b);
	expect(a?.getSQLiteManager()).toBe(cold);
	expect(constructions).toBe(1);
	const coldOnly = workspaces.getSQLiteManager(join(dir, "other"))!;
	await workspaces.shutdownAll();
	expect(() => cold.getDb()).toThrow("not initialized");
	expect(() => coldOnly.getDb()).toThrow("not initialized");
});

test("an outdated extraction format is rebuilt even when its source hash is unchanged", async () => {
	const { dir, indexer, manager } = await fixture();
	const path = put(dir, "FB_Upgrade");
	await indexer.indexAll();
	manager.markFileDirty(path);
	const upgraded = await indexer.indexAll();
	expect(upgraded.indexedFiles).toBe(1);
	expect(upgraded.skippedFiles).toBe(0);
	expect((await indexer.indexAll()).skippedFiles).toBe(1);
});

test("a saved LSP path survives defaults and an explicit cold path change invalidates old snapshots", async () => {
	const dir = mkdtempSync(join(tmpdir(), "st-lsp-config-"));
	const paths: string[] = [];
	const create = (executable: string, workspace: string, manager: STSQLiteManager) => {
		paths.push(executable);
		return new ControlledIndexer(executable, workspace, undefined, undefined, manager);
	};
	const first = new WorkspaceManager(create);
	const second = new WorkspaceManager(create);
	disposals.push(async () => { await first.shutdownAll(); await second.shutdownAll(); rmSync(dir, { recursive: true, force: true }); });
	const file = put(dir, "FB_Persisted");
	const manager = first.getSQLiteManager(dir)!;
	manager.setMeta("lspPath", "original-lsp");
	persist(manager, file, "FUNCTION_BLOCK FB_Persisted\nEND_FUNCTION_BLOCK\n", "FB_Persisted");
	const original = await first.getOrCreateIndexer(dir, undefined, "fallback-lsp");
	expect(paths).toEqual(["original-lsp"]);
	expect((await original!.indexAll()).skippedFiles).toBe(1);
	await first.shutdownAll();
	const changed = await second.getOrCreateIndexer(dir, "updated-lsp");
	expect(paths).toEqual(["original-lsp", "updated-lsp"]);
	expect((await changed!.indexAll()).indexedFiles).toBe(1);
	await expect(second.getOrCreateIndexer(dir, "another-lsp")).rejects.toThrow("Restart the server");
	expect((await changed!.indexAll()).skippedFiles).toBe(1);
});


test("database lifecycle keeps JSON-RPC stdout free of diagnostic logs", async () => {
	const dir = mkdtempSync(join(tmpdir(), "st-stdio-"));
	disposals.push(async () => { rmSync(dir, { recursive: true, force: true }); });
	const moduleUrl = pathToFileURL(resolve("src/st/index.ts")).href;
	const script = `import { STSQLiteManager } from ${JSON.stringify(moduleUrl)};
	const manager = new STSQLiteManager(${JSON.stringify(join(dir, "graph.db"))});
	manager.initialize(); manager.close();`;
	const child = Bun.spawn([process.execPath, "-e", script], { stdout: "pipe", stderr: "pipe" });
	const [stdout, stderr, exitCode] = await Promise.all([
		new Response(child.stdout).text(), new Response(child.stderr).text(), child.exited,
	]);
	expect(exitCode).toBe(0);
	expect(stdout).toBe("");
	expect(stderr).not.toContain("error:");
});

test("edits and no-op retain LSP, while removals await its exit before reindexing dirty callers", async () => {
	const { dir, indexer, manager } = await fixture();
	const caller = put(dir, "A_Caller");
	const target = put(dir, "Z_Target");
	await indexer.indexAll();
	const stopping = deferred();
	const exited = deferred();
	let stopped = 0;
	const client = {
		isRunning: () => true,
		stop: async () => { stopping.resolve(); await exited.promise; stopped++; },
	};
	const state = indexer as unknown as { lspClient: typeof client | null };
	state.lspClient = client;
	expect((await indexer.indexAll()).skippedFiles).toBe(2);
	writeFileSync(caller, "FUNCTION_BLOCK A_Caller\n// Changed body\nEND_FUNCTION_BLOCK\n");
	expect((await indexer.indexAll()).indexedFiles).toBe(1);
	expect(state.lspClient).toBe(client);
	expect(stopped).toBe(0);
	const callerPou = manager.getPOUByNameExact("A_Caller")!;
	manager.bulkInsertFileData(caller, manager.getFileByPath(caller)!.hash, [callerPou], [], [], [], [], [], [{
		id: "pinned-call", from_id: callerPou.id, target_name: "Z_Target", target_kind: "pou",
		target_file: target, type: "CALLS", file_path: caller,
	}]);
	const callsBeforeRemoval = indexer.calls.length;
	unlinkSync(target);
	indexer.beforePersist = async (path) => {
		expect(path).toBe(caller);
		expect(stopped).toBe(1);
		expect(state.lspClient).toBeNull();
	};
	const running = indexer.indexAll();
	await stopping.promise;
	try {
		expect(indexer.calls).toHaveLength(callsBeforeRemoval);
		expect(stopped).toBe(0);
	} finally {
		exited.resolve();
	}
	const result = await running;
	expect(result.removedFiles).toEqual([target]);
	expect(result.indexedFiles).toBe(1);
	expect(result.errors).toBe(0);
	expect(stopped).toBe(1);
	state.lspClient = client;
	await indexer.resetGraph();
	expect(stopped).toBe(2);
	expect(state.lspClient).toBeNull();
});

test("cold deletion cleanup does not start LSP when no files need indexing", async () => {
	const dir = mkdtempSync(join(tmpdir(), "st-cold-delete-"));
	const indexer = new STIndexer("this-executable-does-not-exist", dir);
	await indexer.start();
	disposals.push(async () => { await indexer.stop(); rmSync(dir, { recursive: true, force: true }); });
	const file = put(dir, "Removed");
	const manager = indexer.getSQLiteManager()!;
	persist(manager, file, "FUNCTION_BLOCK Removed\nEND_FUNCTION_BLOCK\n", "Removed");
	unlinkSync(file);
	const result = await indexer.indexAll();
	expect(result.removedFiles).toEqual([file]);
	expect(result.indexedFiles).toBe(0);
	expect(result.errors).toBe(0);
	expect(manager.getAllPOUs()).toEqual([]);
	expect((indexer as unknown as { lspClient: null }).lspClient).toBeNull();
});

test("deletions discovered after indexing also await retirement before returning", async () => {
	const { dir, indexer } = await fixture();
	const caller = put(dir, "A_Caller");
	const target = put(dir, "Z_Target");
	await indexer.indexAll();
	const stopping = deferred();
	const exited = deferred();
	const client = { stop: async () => { stopping.resolve(); await exited.promise; } };
	const state = indexer as unknown as { lspClient: typeof client | null };
	state.lspClient = client;
	indexer.beforePersist = async () => { unlinkSync(target); };
	let finished = false;
	const running = indexer.indexFiles([caller], { forceReindex: true }).then((result) => { finished = true; return result; });
	await stopping.promise;
	try {
		expect(finished).toBe(false);
		expect(state.lspClient).toBeNull();
	} finally {
		exited.resolve();
	}
	const result = await running;
	expect(result.removedFiles).toEqual([target]);
	expect(result.errors).toBe(0);
});
