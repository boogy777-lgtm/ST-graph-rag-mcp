import { expect, test } from "bun:test";
import { existsSync, mkdtempSync, renameSync, rmSync, unlinkSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { exportObsidianVault } from "../src/obsidian/exporter.js";
import { STIndexer } from "../src/st/indexer.js";

test("indexes a real ST file and exports it to Obsidian", async () => {
	const lspPath = resolve(
		"bin",
		process.platform === "win32" ? "trust-lsp.exe" : "trust-lsp",
	);
	expect(existsSync(lspPath)).toBe(true);
	const workspaceDir = mkdtempSync(join(tmpdir(), "st-graph-rag-e2e-"));
	const fixturePath = join(workspaceDir, "FB_BaseController.st");
	const vaultPath = join(workspaceDir, "vault");
	const indexer = new STIndexer(lspPath, workspaceDir);

	try {
		writeFileSync(
			fixturePath,
			"FUNCTION_BLOCK FB_BaseController\nEND_FUNCTION_BLOCK\n",
		);
		await indexer.start();
		const result = await indexer.indexFiles([fixturePath]);
		expect(result.errors).toBe(0);
		expect(result.indexedFiles).toBe(1);

		const manager = indexer.getSQLiteManager();
		if (!manager) throw new Error("Missing SQLite manager");
		expect(manager.getAllPOUs().some((pou) => pou.name === "FB_BaseController")).toBe(true);

		const stats = await exportObsidianVault(manager, {
			vaultPath,
			mode: "full",
			includeMermaid: true,
		});
		expect(stats.pousExported).toBe(1);
		expect(existsSync(join(vaultPath, "pous", "FB_BaseController.md"))).toBe(true);
	} finally {
		try {
			await indexer.stop();
		} finally {
			rmSync(workspaceDir, { recursive: true, force: true });
		}
	}
}, 60_000);


test("real LSP indexing keeps forward links correct through incremental edits, rename and deletion", async () => {
	const lspPath = resolve("bin", process.platform === "win32" ? "trust-lsp.exe" : "trust-lsp");
	expect(existsSync(lspPath)).toBe(true);
	const workspace = mkdtempSync(join(tmpdir(), "st-graph-rag-incremental-e2e-"));
	const callerPath = join(workspace, "A_Main.st");
	const targetPath = join(workspace, "Z_Later.st");
	const renamedPath = join(workspace, "Y_Renamed.st");
	const callerSource = [
		"PROGRAM PRG_Main", "VAR", "  result : INT;", "END_VAR",
		"result := FC_Later(value := 1);", "END_PROGRAM", "",
	].join("\n");
	const targetSource = (increment: number) => [
		"FUNCTION FC_Later : INT", "VAR_INPUT", "  value : INT;", "END_VAR",
		`FC_Later := value + ${increment};`, "END_FUNCTION", "",
	].join("\n");
	const indexer = new STIndexer(lspPath, workspace);
	try {
		writeFileSync(callerPath, callerSource);
		writeFileSync(targetPath, targetSource(1));
		await indexer.start();
		const first = await indexer.indexAll();
		expect(first.errors).toBe(0);
		expect(first.indexedFiles).toBe(2);
		const manager = indexer.getSQLiteManager()!;
		const caller = manager.getPOUByNameExact("PRG_Main")!;
		const target = manager.getPOUByNameExact("FC_Later")!;
		expect(caller).toBeDefined();
		expect(target).toBeDefined();
		const originalCalls = manager.getOutgoingCalls(caller.id);
		expect(originalCalls.some((edge) => edge.to_id === target.id)).toBe(true);
		const changes = () => manager.getDb().query("SELECT total_changes() AS count").get().count as number;
		const beforeNoop = changes();
		const noop = await indexer.indexAll();
		expect(noop.errors).toBe(0);
		expect(noop.skippedFiles).toBe(2);
		expect(noop.indexedFiles).toBe(0);
		expect(changes()).toBe(beforeNoop);

		writeFileSync(targetPath, targetSource(2));
		const edited = await indexer.indexAll();
		expect(edited.errors).toBe(0);
		expect(edited.indexedFiles).toBe(1);
		expect(edited.skippedFiles).toBe(1);
		expect(manager.getOutgoingCalls(caller.id)).toEqual(originalCalls);

		const exported = await exportObsidianVault(manager, {
			vaultPath: join(workspace, "vault"), mode: "full", includeMermaid: true,
		});
		expect(exported.pousExported).toBe(2);

		const pinned = manager.getDb().query(`
			SELECT COUNT(*) AS count FROM st_symbolic_references
			WHERE file_path = ? AND type = 'CALLS' AND target_file IS NOT NULL
		`).get(callerPath).count > 0;
		renameSync(targetPath, renamedPath);
		const renamed = await indexer.indexAll();
		expect(renamed.errors).toBe(0);
		expect(renamed.removedFiles).toContain(targetPath);
		expect(renamed.indexedFiles).toBe(pinned ? 2 : 1);
		const newTarget = manager.getPOUByNameExact("FC_Later")!;
		expect(newTarget.file_path).toBe(renamedPath);
		expect(newTarget.id).not.toBe(target.id);
		expect({
			calls: manager.getOutgoingCalls(caller.id),
			references: manager.getDb().query(
				"SELECT target_name, target_file, from_id, metadata FROM st_symbolic_references WHERE file_path = ?",
			).all(callerPath),
			target: newTarget,
		}).toMatchObject({
			calls: expect.arrayContaining([expect.objectContaining({ to_id: newTarget.id })]),
		});
		expect(manager.getOutgoingCalls(caller.id).some((edge) => edge.to_id === target.id)).toBe(false);

		unlinkSync(renamedPath);
		const deleted = await indexer.indexAll();
		expect(deleted.errors).toBe(0);
		expect(deleted.removedFiles).toContain(renamedPath);
		expect(manager.getPOUByNameExact("FC_Later")).toBeUndefined();
		expect(manager.getOutgoingCalls(caller.id)).toEqual([]);
		const dangling = manager.getDb().query(`
			SELECT COUNT(*) AS count FROM st_relationships r
			WHERE (NOT EXISTS (SELECT 1 FROM st_pous WHERE id = r.from_id)
			  AND NOT EXISTS (SELECT 1 FROM st_types WHERE id = r.from_id))
			OR (NOT EXISTS (SELECT 1 FROM st_pous WHERE id = r.to_id)
			  AND NOT EXISTS (SELECT 1 FROM st_types WHERE id = r.to_id))
		`).get().count;
		expect(dangling).toBe(0);

		writeFileSync(callerPath, callerSource.replace("FC_Later(value := 1)", "DefinitelyUnknownIdentifier"));
		const invalid = await indexer.indexFiles([callerPath]);
		expect(invalid.errors).toBe(0);
		expect(manager.getDiagnosticsByFile(callerPath).some((diagnostic) => diagnostic.severity === 1)).toBe(true);
		writeFileSync(callerPath, callerSource.replace("FC_Later(value := 1)", "1"));
		const fixed = await indexer.indexFiles([callerPath]);
		expect(fixed.errors).toBe(0);
		expect(manager.getDiagnosticsByFile(callerPath).some((diagnostic) => diagnostic.severity === 1)).toBe(false);
	} finally {
		try { await indexer.stop(); }
		finally { rmSync(workspace, { recursive: true, force: true }); }
	}
}, 120_000);
