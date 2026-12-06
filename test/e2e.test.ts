import { expect, test } from "bun:test";
import { existsSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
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
