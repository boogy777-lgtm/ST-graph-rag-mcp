import { afterEach, expect, test } from "bun:test";
import { spawnSync } from "node:child_process";
import { existsSync, mkdirSync, mkdtempSync, readFileSync, readdirSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { pathToFileURL } from "node:url";
import { version } from "../package.json";
import { type CliServices, runCli } from "../src/cli/index.js";
import { STSQLiteManager } from "../src/st/index.js";

const directories: string[] = [];
afterEach(() => { for (const dir of directories.splice(0)) rmSync(dir, { recursive: true, force: true }); });
const entry = resolve(import.meta.dir, "../src/index.ts");
function temporaryDirectory() {
	const dir = mkdtempSync(join(tmpdir(), "st-cli-"));
	directories.push(dir);
	return dir;
}
function execute(args: string[], cwd: string, environment: Record<string, string> = {}) {
	return spawnSync(process.execPath, [entry, ...args], {
		cwd, encoding: "utf8", timeout: 8000,
		env: { ...process.env, TRUST_LSP_PATH: join(cwd, "absent-lsp"), ...environment },
	});
}

test("the default and explicit serve commands share one handler; validation never starts services", async () => {
	let served = 0;
	let exported = 0;
	const output: string[] = [];
	const errors: string[] = [];
	const services: CliServices = {
		serve: async () => { served++; },
		exportObsidian: async () => { exported++; throw new Error("unexpected export"); },
		stdout: (text) => { output.push(text); },
		stderr: (text) => { errors.push(text); },
	};
	expect(await runCli([], services)).toBe(0);
	expect(await runCli(["serve"], services)).toBe(0);
	expect(served).toBe(2);
	for (const args of [["unknown"], ["serve", "extra"], ["export-obsidian"],
		["export-obsidian", "ws", "vault", "extra"], ["export-obsidian", "ws", "vault", "--typo"],
		["help", "unknown"], ["constructor"], ["version", "extra"]]) {
		expect(await runCli(args, services)).toBe(1);
	}
	expect(served).toBe(2);
	expect(exported).toBe(0);
	expect(output).toEqual([]);
	expect(errors).toHaveLength(8);
});

test("entry imports, help and version exit without creating a workspace, dashboard or LSP", () => {
	const cwd = temporaryDirectory();
	const imported = spawnSync(process.execPath, ["-e", `import ${JSON.stringify(pathToFileURL(entry).href)}; console.log('imported');`], {
		cwd, encoding: "utf8", timeout: 8000,
	});
	expect(imported.status).toBe(0);
	expect(imported.stdout.trim()).toBe("imported");
	expect(imported.stderr).toBe("");
	for (const args of [["--help"], ["help", "export-obsidian"], ["serve", "--help"], ["export-obsidian", "--help"]]) {
		const result = execute(args, cwd);
		expect(result.status).toBe(0);
		expect(result.stdout).toContain("Usage: st-graph-rag-mcp");
		expect(result.stderr).toBe("");
	}
	const result = execute(["--version"], cwd);
	expect(result.status).toBe(0);
	expect(result.stdout.trim()).toBe(version);
	expect(result.stderr).toBe("");
	expect(readdirSync(cwd)).toEqual([]);
}, 20_000);

test("unknown commands and missing export databases fail on stderr without starting MCP", () => {
	const cwd = temporaryDirectory();
	for (const args of [["missing-command"], ["export-obsidian", cwd, join(cwd, "vault")]]) {
		const result = execute(args, cwd);
		expect(result.status).toBe(1);
		expect(result.stdout).toBe("");
		expect(result.stderr).toContain("[st-graph-rag-mcp]");
		expect(result.stderr).not.toContain("Starting ST MCP Server");
	}
	expect(readdirSync(cwd)).toEqual([]);
});

test("failed dashboard publication exits with an error and preserves pre-existing paths", () => {
	const cwd = temporaryDirectory();
	const failStartup = (portPath: string) => {
		const result = execute(["serve"], cwd, { PORT_FILE: portPath });
		expect(result.status).toBe(1);
		expect(result.error).toBeUndefined();
		expect(result.stdout).toBe("");
		expect(result.stderr).toContain("[st-graph-rag-mcp]");
	};
	const directory = join(cwd, "port-is-directory");
	mkdirSync(directory);
	writeFileSync(join(directory, "sentinel"), "keep directory");
	failStartup(directory);
	expect(readFileSync(join(directory, "sentinel"), "utf8")).toBe("keep directory");
	const parentFile = join(cwd, "parent-is-file");
	writeFileSync(parentFile, "keep parent");
	failStartup(join(parentFile, "ui.port"));
	expect(readFileSync(parentFile, "utf8")).toBe("keep parent");
	const secondary = join(cwd, "secondary");
	mkdirSync(secondary);
	mkdirSync(join(secondary, "ui.url.txt"));
	writeFileSync(join(secondary, "ui.url.txt", "sentinel"), "keep secondary");
	const primary = join(secondary, "ui.port");
	failStartup(primary);
	expect(existsSync(primary)).toBe(false);
	writeFileSync(primary, "keep primary");
	failStartup(primary);
	expect(readFileSync(primary, "utf8")).toBe("keep primary");
	expect(readFileSync(join(secondary, "ui.url.txt", "sentinel"), "utf8")).toBe("keep secondary");
}, 40_000);

test("the CLI exports real indexed source, honors full and Mermaid flags, and reuses the incremental cache", () => {
	const workspace = temporaryDirectory();
	const vault = join(workspace, "vault with spaces");
	const file = join(workspace, "FB_Example.st");
	const source = "FUNCTION_BLOCK FB_Example\nEND_FUNCTION_BLOCK\n";
	writeFileSync(file, source);
	const manager = new STSQLiteManager(join(workspace, ".code-graph-rag", "st-graph.db"));
	try {
		manager.initialize();
		manager.bulkInsertFileData(file, "fixture", [{
			id: "example", name: "FB_Example", pou_type: "FUNCTION_BLOCK", file_path: file,
			start_line: 1, end_line: 2, created_at: 0, updated_at: 0,
		}], [], [], [], [], []);
	} finally { manager.close(); }
	const full = execute(["export-obsidian", workspace, vault, "--full", "--no-mermaid"], workspace);
	expect(full.status).toBe(0);
	expect(JSON.parse(full.stdout)).toMatchObject({ mode: "full", pousExported: 1, filesSkipped: 0 });
	expect(readFileSync(join(vault, "pous", "FB_Example.md"), "utf8")).toContain("FUNCTION_BLOCK FB_Example");
	expect(readFileSync(join(vault, "_index.md"), "utf8")).not.toContain("```mermaid");
	const incremental = execute(["export-obsidian", workspace, vault], workspace);
	expect(incremental.status).toBe(0);
	expect(JSON.parse(incremental.stdout)).toMatchObject({ mode: "incremental", pousExported: 0, filesSkipped: 1 });
	expect(readFileSync(join(vault, "_index.md"), "utf8")).toContain("```mermaid");
	expect(existsSync(join(workspace, ".code-graph-rag", "ui.port"))).toBe(false);
	expect(full.stderr + incremental.stderr).not.toContain("Starting ST MCP Server");
}, 20_000);
