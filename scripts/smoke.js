#!/usr/bin/env bun
/**
 * Smoke test for ST Graph RAG MCP server (v3.0 — Bun build).
 *
 * Validates:
 *   1. bin/st-graph-rag-mcp.exe exists and has correct size (>50MB).
 *   2. bin/obsidian-export.exe exists and supports --help output.
 *   3. The compiled MCP server reports its real version/tools over stdio and
 *      indexes an empty workspace without requiring an LSP executable.
 *
 * Usage: bun run scripts/smoke.js
 */

import assert from "node:assert/strict";
import { existsSync, mkdtempSync, rmSync, statSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { spawnSync } from "node:child_process";
import { Client } from "@modelcontextprotocol/sdk/client/index.js";
import { StdioClientTransport } from "@modelcontextprotocol/sdk/client/stdio.js";
import { version } from "../package.json";

const projectRoot = resolve(import.meta.dir, "..");
const binDir = resolve(projectRoot, "bin");

const exeExt = process.platform === "win32" ? ".exe" : "";
const indexPath = resolve(binDir, `st-graph-rag-mcp${exeExt}`);
const obsidianPath = resolve(binDir, `obsidian-export${exeExt}`);

function fail(msg) {
	console.error(`SMOKE FAIL: ${msg}`);
	process.exit(1);
}

function pass(msg) {
	console.log(`SMOKE PASS: ${msg}`);
}

// 1. Check MCP server binary
if (!existsSync(indexPath)) {
	fail(`bin/st-graph-rag-mcp${exeExt} missing — run 'bun run scripts/build.ts' first`);
}

const indexSize = statSync(indexPath).size;
if (indexSize < 50 * 1024 * 1024) {
	fail(`bin/st-graph-rag-mcp${exeExt} is too small (${(indexSize / 1024 / 1024).toFixed(1)} MB). Expected >50MB bundled Bun executable.`);
}
pass(`st-graph-rag-mcp executable verified (${(indexSize / 1024 / 1024).toFixed(1)} MB)`);

// 2. Check Obsidian export binary
if (!existsSync(obsidianPath)) {
	fail(`bin/obsidian-export${exeExt} missing — run 'bun run scripts/build.ts' first`);
}

const obsSize = statSync(obsidianPath).size;
if (obsSize < 50 * 1024 * 1024) {
	fail(`bin/obsidian-export${exeExt} is too small. Expected >50MB.`);
}

// Test executing the obsidian export tool
const res = spawnSync(obsidianPath, [], { encoding: "utf8" });
if (!res.stdout.includes("Usage: obsidian-export") && !res.stderr.includes("Usage: obsidian-export")) {
	fail(`obsidian-export binary failed to print usage instructions. Output: ${res.stdout || res.stderr}`);
}
pass(`obsidian-export executable verified and responsive (${(obsSize / 1024 / 1024).toFixed(1)} MB)`);

// Exercise the real compiled process in an isolated workspace. A missing LSP
// path is intentional: an empty/no-change index must not spawn the compiler.
const workspace = mkdtempSync(join(tmpdir(), "st-mcp-smoke-"));
const client = new Client({ name: "st-mcp-smoke", version: "1.0.0" });
const transport = new StdioClientTransport({
	command: indexPath,
	cwd: workspace,
	stderr: "pipe",
});
const protocolErrors = [];
let serverLog = "";
client.onerror = (error) => protocolErrors.push(error);
transport.stderr?.on("data", (data) => {
	serverLog = (serverLog + data.toString()).slice(-8000);
});

async function callTool(name, args) {
	const result = await client.callTool(
		{ name, arguments: args },
		undefined,
		{ timeout: 10000 },
	);
	assert.notEqual(result.isError, true, JSON.stringify(result));
	const text = result.content.find((item) => item.type === "text");
	assert.ok(text, `${name} returned no text payload`);
	return JSON.parse(text.text);
}

let smokeError;
try {
	await client.connect(transport, { timeout: 10000 });
	assert.equal(client.getServerVersion()?.version, version);
	const { tools } = await client.listTools(undefined, { timeout: 10000 });
	const reported = await callTool("get_version", {});
	assert.equal(reported.version, version);
	assert.deepEqual(
		[...reported.features].sort(),
		tools.map((tool) => tool.name).sort(),
	);
	const indexed = await callTool("index", {
		directory: workspace,
		lspPath: join(workspace, "intentionally-absent-lsp"),
	});
	assert.equal(indexed.success, true);
	assert.equal(indexed.stats.totalFiles, 0);
	assert.equal(indexed.stats.errors, 0);
	await callTool("health", { directory: workspace });
	assert.deepEqual(protocolErrors, [], "Unexpected non-JSON-RPC stdout");
	pass(`MCP stdio, bundled version ${version}, ${tools.length} tools and lazy LSP verified`);
} catch (error) {
	smokeError = error;
} finally {
	await client.close();
	rmSync(workspace, { recursive: true, force: true });
}
if (smokeError) fail(`${smokeError}\n${serverLog}`);
