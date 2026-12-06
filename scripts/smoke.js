#!/usr/bin/env bun
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { existsSync, mkdirSync, mkdtempSync, readFileSync, readdirSync, rmSync, statSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { Client } from "@modelcontextprotocol/sdk/client/index.js";
import { StdioClientTransport } from "@modelcontextprotocol/sdk/client/stdio.js";
import { version } from "../package.json";
import { STSQLiteManager } from "../src/st/index.js";

const projectRoot = resolve(import.meta.dir, "..");
const exeExt = process.platform === "win32" ? ".exe" : "";
const executable = resolve(projectRoot, "bin", `st-graph-rag-mcp${exeExt}`);
const REQUIRED_TOOLS = Object.freeze([
	"index", "search", "references", "call_hierarchy", "batch_index", "health",
	"variable_flow", "fb_instances", "call_chain", "global_vars", "impact_analysis", "metrics",
	"state_machine", "data_flow_graph", "list_file_entities", "get_graph", "get_entity_source",
	"detect_code_clones", "get_version", "reset_graph", "obsidian_export",
]);

function pass(message) { console.log(`SMOKE PASS: ${message}`); }

function execute(args, cwd, expectedCode = 0, environment = {}) {
	const result = spawnSync(executable, args, {
		cwd, encoding: "utf8", timeout: 10000,
		env: { ...process.env, TRUST_LSP_PATH: join(cwd, "intentionally-absent-lsp"), ...environment },
	});
	assert.equal(result.status, expectedCode, `${args.join(" ")}: ${result.error || result.stderr || result.stdout}`);
	return result;
}

function checkPassiveCommands(cwd) {
	for (const args of [["--help"], ["serve", "--help"], ["export-obsidian", "--help"]]) {
		const result = execute(args, cwd);
		assert.match(result.stdout, /Usage: st-graph-rag-mcp/);
		assert.equal(result.stderr, "");
	}
	const versionResult = execute(["--version"], cwd);
	assert.equal(versionResult.stdout.trim(), version);
	assert.equal(versionResult.stderr, "");
	const unknown = execute(["unknown-command"], cwd, 1);
	assert.equal(unknown.stdout, "");
	assert.match(unknown.stderr, /Unknown command/);
	assert.deepEqual(readdirSync(cwd), [], "Passive CLI commands created workspace files");
	pass("help, version and invalid-command behavior without workspace side effects");
}

function checkExport(workspace, vault) {
	const file = join(workspace, "FB_Smoke.st");
	writeFileSync(file, "FUNCTION_BLOCK FB_Smoke\nEND_FUNCTION_BLOCK\n");
	const manager = new STSQLiteManager(join(workspace, ".code-graph-rag", "st-graph.db"));
	try {
		manager.initialize();
		manager.bulkInsertFileData(file, "smoke", [{
			id: "smoke", name: "FB_Smoke", pou_type: "FUNCTION_BLOCK", file_path: file,
			start_line: 1, end_line: 2, created_at: 0, updated_at: 0,
		}], [], [], [], [], []);
	} finally { manager.close(); }
	const full = execute(["export-obsidian", workspace, vault, "--full", "--no-mermaid"], workspace);
	const exported = JSON.parse(full.stdout);
	assert.equal(exported.mode, "full");
	assert.equal(exported.pousExported, 1);
	assert.match(readFileSync(join(vault, "pous", "FB_Smoke.md"), "utf8"), /FUNCTION_BLOCK FB_Smoke/);
	assert.ok(!readFileSync(join(vault, "_index.md"), "utf8").includes("```mermaid"));
	const incremental = JSON.parse(execute(["export-obsidian", workspace, vault], workspace).stdout);
	assert.equal(incremental.pousExported, 0);
	assert.equal(incremental.filesSkipped, 1);
	assert.ok(readFileSync(join(vault, "_index.md"), "utf8").includes("```mermaid"));
	assert.equal(existsSync(join(workspace, ".code-graph-rag", "ui.port")), false);
	pass("unified export command reads real SQLite/source, writes Markdown and honors export flags");
}

function checkStartupFailures(cwd) {
	const failStartup = (portPath) => {
		const result = execute(["serve"], cwd, 1, { PORT_FILE: portPath });
		assert.equal(result.stdout, "");
		assert.match(result.stderr, /\[st-graph-rag-mcp\]/);
	};
	const directory = join(cwd, "port-is-directory");
	mkdirSync(directory);
	writeFileSync(join(directory, "sentinel"), "keep directory");
	failStartup(directory);
	assert.equal(readFileSync(join(directory, "sentinel"), "utf8"), "keep directory");
	const parentFile = join(cwd, "parent-is-file");
	writeFileSync(parentFile, "keep parent");
	failStartup(join(parentFile, "ui.port"));
	assert.equal(readFileSync(parentFile, "utf8"), "keep parent");
	const secondary = join(cwd, "secondary");
	mkdirSync(secondary);
	mkdirSync(join(secondary, "ui.url.txt"));
	writeFileSync(join(secondary, "ui.url.txt", "sentinel"), "keep secondary");
	const primary = join(secondary, "ui.port");
	failStartup(primary);
	assert.equal(existsSync(primary), false);
	writeFileSync(primary, "keep primary");
	failStartup(primary);
	assert.equal(readFileSync(primary, "utf8"), "keep primary");
	assert.equal(readFileSync(join(secondary, "ui.url.txt", "sentinel"), "utf8"), "keep secondary");
	pass("failed dashboard publication exits without listeners or destructive path cleanup");
}

async function checkMcp(args, workspace) {
	const client = new Client({ name: "st-mcp-smoke", version: "1.0.0" });
	const transport = new StdioClientTransport({ command: executable, args, cwd: workspace, stderr: "pipe" });
	const protocolErrors = [];
	let serverLog = "";
	client.onerror = (error) => protocolErrors.push(error);
	transport.stderr?.on("data", (data) => { serverLog = (serverLog + data.toString()).slice(-8000); });
	async function callTool(name, arguments_) {
		const result = await client.callTool({ name, arguments: arguments_ }, undefined, { timeout: 10000 });
		assert.notEqual(result.isError, true, JSON.stringify(result));
		const text = result.content.find((item) => item.type === "text");
		assert.ok(text, `${name} returned no text payload`);
		return JSON.parse(text.text);
	}
	try {
		await client.connect(transport, { timeout: 10000 });
		assert.equal(client.getServerVersion()?.version, version);
		const { tools } = await client.listTools(undefined, { timeout: 10000 });
		assert.deepEqual(tools.map((tool) => tool.name).sort(), [...REQUIRED_TOOLS].sort());
		const reported = await callTool("get_version", {});
		assert.equal(reported.version, version);
		assert.deepEqual([...reported.features].sort(), [...REQUIRED_TOOLS].sort());
		const indexed = await callTool("index", { directory: workspace, lspPath: join(workspace, "intentionally-absent-lsp") });
		assert.equal(indexed.success, true);
		assert.equal(indexed.stats.totalFiles, 0);
		assert.equal(indexed.stats.errors, 0);
		await callTool("health", { directory: workspace });
		assert.deepEqual(protocolErrors, [], "Unexpected non-JSON-RPC stdout");
	} catch (error) {
		throw new Error(`${error}\n${serverLog}`);
	} finally {
		await client.close();
	}
	assert.equal(existsSync(join(workspace, ".code-graph-rag", "ui.port")), false, "MCP shutdown left the dashboard running");
	pass(`MCP ${args.length ? "serve" : "default"}: stdio, version ${version}, 21 tools, lazy LSP and shutdown verified`);
}

async function main() {
	assert.ok(existsSync(executable) && statSync(executable).isFile(), `Missing executable: ${executable}. Run bun run build first.`);
	const root = mkdtempSync(join(tmpdir(), "st-unified-smoke-"));
	try {
		const cold = join(root, "cold");
		const exported = join(root, "exported");
		const defaultWorkspace = join(root, "mcp-default");
		const explicitWorkspace = join(root, "mcp-serve");
		const failures = join(root, "startup-failures");
		for (const directory of [cold, exported, defaultWorkspace, explicitWorkspace, failures]) mkdirSync(directory);
		checkPassiveCommands(cold);
		checkStartupFailures(failures);
		checkExport(exported, join(root, "vault"));
		await checkMcp([], defaultWorkspace);
		await checkMcp(["serve"], explicitWorkspace);
	} finally { rmSync(root, { recursive: true, force: true }); }
}

main().catch((error) => { console.error(`SMOKE FAIL: ${error}`); process.exitCode = 1; });
