import { spawn, spawnSync } from "node:child_process";
import { createHash } from "node:crypto";
import {
	mkdirSync,
	mkdtempSync,
	readFileSync,
	rmSync,
	writeFileSync,
} from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { createInterface } from "node:readline";
import { createMCPTools } from "../src/mcp/st-tools.js";
import { STSQLiteManager } from "../src/st/index.js";

const root = resolve(import.meta.dir, "..");
const fixtureDir = join(root, "test/fixtures/rust-migration");
const baseline = "85296773d02bd1dd9ac0df482e27b785be55faa1";
const workspace = mkdtempSync(join(tmpdir(), "st-rust-baseline-"));
const placeholder = "$WORKSPACE";
const timeoutMs = 15_000;
const sha256 = (value: string | Buffer) =>
	createHash("sha256").update(value).digest("hex");
type JsonRecord = Record<string, unknown>;
type Seed = {
	sourceFiles: Record<string, string>;
	tables: Record<string, JsonRecord[]>;
};
const seed = JSON.parse(
	readFileSync(join(fixtureDir, "seed.json"), "utf8"),
) as Seed;
const encode = (value: unknown) => JSON.stringify(value, null, 2) + "\n";
const expand = (value: unknown): unknown => {
	if (typeof value === "string")
		return value.replaceAll(placeholder, workspace.replaceAll("\\", "/"));
	if (Array.isArray(value)) return value.map(expand);
	if (value && typeof value === "object")
		return Object.fromEntries(
			Object.entries(value).map(([key, item]) => [key, expand(item)]),
		);
	return value;
};
const normalize = (text: string) =>
	text
		.replaceAll(workspace.replaceAll("\\", "\\\\"), placeholder)
		.replaceAll(workspace.replaceAll("\\", "/"), placeholder)
		.replaceAll(workspace, placeholder);

function save(name: string, value: unknown): void {
	writeFileSync(join(fixtureDir, name), encode(value));
}

function populate(): JsonRecord {
	for (const [file, source] of Object.entries(seed.sourceFiles)) {
		writeFileSync(join(workspace, file), source);
	}
	const store = new STSQLiteManager(
		join(workspace, ".code-graph-rag/st-graph.db"),
	);
	store.initialize();
	try {
		const db = store.getDb();
		db.transaction(() => {
			for (const [table, rows] of Object.entries(seed.tables)) {
				if (!/^st_[a-z_]+$/.test(table))
					throw new Error(`Invalid fixture table: ${table}`);
				for (const row of rows) {
					const columns = Object.keys(row);
					if (columns.some((name) => !/^[a-z_]+$/.test(name)))
						throw new Error("Invalid fixture column");
					db.query(
						`INSERT INTO ${table} (${columns.join(",")}) VALUES (${columns.map(() => "?").join(",")})`,
					).run(
						...(Object.values(expand(row) as JsonRecord) as (
							| string
							| number
							| null
						)[]),
					);
				}
			}
			for (const [file, source] of Object.entries(seed.sourceFiles)) {
				const path = `${workspace.replaceAll("\\", "/")}/${file}`;
				const pous = seed.tables.st_pous.filter(
					(pou) => pou.file_path === `${placeholder}/${file}`,
				);
				const variables = seed.tables.st_variables.filter((variable) =>
					pous.some((pou) => pou.id === variable.pou_id),
				);
				store.upsertFile({
					path,
					hash: sha256(source),
					last_indexed: 1735689600000,
					pou_count: pous.length,
					var_count: variables.length,
					index_version: 1,
				});
			}
		})();
		return {
			sqliteVersion: db.query("SELECT sqlite_version() AS version").get(),
			schema: db
				.query(
					"SELECT type, name, tbl_name, sql FROM sqlite_master WHERE name NOT LIKE 'sqlite_%' ORDER BY type, name",
				)
				.all(),
			meta: db.query("SELECT key, value FROM st_meta ORDER BY key").all(),
			rows: Object.fromEntries(
				[...Object.keys(seed.tables), "st_files"].map((table) => [
					table,
					db.query(`SELECT * FROM ${table} ORDER BY rowid`).all(),
				]),
			),
		};
	} finally {
		store.close();
	}
}

const valid: Record<string, JsonRecord> = {
	index: {},
	search: { query: "Pump" },
	references: { entityName: "FB_Pump" },
	call_hierarchy: { entityName: "FB_Pump" },
	batch_index: { statusOnly: true },
	health: {},
	variable_flow: { pouName: "FB_Pump" },
	fb_instances: { fbName: "FB_Pump" },
	call_chain: { pouName: "PRG_Main" },
	global_vars: {},
	impact_analysis: { entityName: "FB_Pump" },
	metrics: {},
	state_machine: {},
	data_flow_graph: { startPou: "PRG_Main" },
	get_version: {},
	reset_graph: {},
	list_file_entities: { filePath: "$WORKSPACE/PRG_Main.st" },
	get_graph: {},
	get_entity_source: { entityName: "FB_Pump" },
	detect_code_clones: {},
	obsidian_export: { vaultPath: "$WORKSPACE/vault" },
};

function codecs(): unknown {
	const { registry } = createMCPTools();
	return [...registry].map(([tool, definition]) => {
		const input = valid[tool];
		if (!input) throw new Error(`Missing codec fixture for ${tool}`);
		const cases: { name: string; input?: unknown }[] = [
			{ name: "arguments-missing" },
			{ name: "arguments-null", input: null },
			{ name: "arguments-array", input: [] },
			{ name: "empty-object", input: {} },
			{ name: "valid", input },
			{
				name: "unknown-field",
				input: { ...input, unexpected: "kept-or-stripped" },
			},
			{
				name: "hidden-directory",
				input: { ...input, directory: "$WORKSPACE" },
			},
		];
		const shape =
			"shape" in definition.inputSchema
				? (definition.inputSchema.shape as Record<string, unknown>)
				: {};
		for (const key of Object.keys(shape)) {
			cases.push({ name: `${key}-null`, input: { ...input, [key]: null } });
		}
		for (const key of [
			"limit",
			"contextLines",
			"minVariables",
			"maxDepth",
			"maxFilesPerBatch",
		].filter((key) => key in shape)) {
			for (const number of [0, -1, 0.5, 101])
				cases.push({
					name: `${key}-${number}`,
					input: { ...input, [key]: number },
				});
		}
		return {
			tool,
			codecNote:
				tool === "get_version"
					? "This records its exported schema; the baseline handler ignores arguments instead of calling parse."
					: undefined,
			cases: cases.map((entry) => {
				const parsed = definition.inputSchema.safeParse(entry.input);
				return {
					...entry,
					outcome: parsed.success
						? { success: true, data: parsed.data }
						: { success: false, issues: parsed.error.issues },
				};
			}),
		};
	});
}

class Wire {
	readonly child;
	readonly lines: { channel: "request" | "response"; line: string }[] = [];
	readonly pending = new Map<
		string,
		{
			resolve(value: JsonRecord): void;
			reject(error: Error): void;
			timer: ReturnType<typeof setTimeout>;
		}
	>();
	readonly stderr: string[] = [];
	constructor() {
		this.child = spawn(
			process.execPath,
			[join(root, "src/index.ts"), "serve"],
			{
				cwd: workspace,
				env: {
					...process.env,
					MCP_ABSOLUTE_PATHS: "",
					MCP_PROGRESS_JSON: "",
					PORT_FILE: join(workspace, ".code-graph-rag/ui.port"),
					TRUST_LSP_PATH: join(workspace, "missing-trust-lsp"),
				},
				stdio: ["pipe", "pipe", "pipe"],
			},
		);
		this.child.stderr.on("data", (value: Buffer) =>
			this.stderr.push(value.toString()),
		);
		const reader = createInterface({ input: this.child.stdout });
		reader.on("line", (line) => {
			this.lines.push({ channel: "response", line: normalize(line) });
			try {
				const response = JSON.parse(line) as JsonRecord;
				const item = this.pending.get(String(response.id));
				if (!item) return;
				clearTimeout(item.timer);
				this.pending.delete(String(response.id));
				item.resolve(response);
			} catch (error) {
				for (const item of this.pending.values())
					item.reject(new Error(`Invalid MCP stdout: ${String(error)}`));
			}
		});
		this.child.on("exit", (code, signal) => {
			for (const item of this.pending.values()) {
				clearTimeout(item.timer);
				item.reject(
					new Error(
						`Baseline exited while request pending: ${code}/${signal}\n${this.stderr.join("")}`,
					),
				);
			}
			this.pending.clear();
		});
	}
	write(value: JsonRecord): void {
		const line = JSON.stringify(value);
		this.lines.push({ channel: "request", line: normalize(line) });
		this.child.stdin.write(line + "\n");
	}
	async request(
		id: string,
		method: string,
		params?: unknown,
	): Promise<JsonRecord> {
		const response = new Promise<JsonRecord>((resolveResponse, reject) => {
			const timer = setTimeout(() => {
				this.pending.delete(id);
				reject(new Error(`Timed out: ${id}`));
			}, timeoutMs);
			this.pending.set(id, { resolve: resolveResponse, reject, timer });
		});
		this.write({
			jsonrpc: "2.0",
			id,
			method,
			...(params === undefined ? {} : { params }),
		});
		return response;
	}
	async stop(): Promise<number | null> {
		if (this.child.exitCode !== null) return this.child.exitCode;
		const exit = new Promise<number | null>((resolveExit, reject) => {
			const timer = setTimeout(() => {
				this.child.kill("SIGKILL");
				reject(new Error("Baseline did not exit after EOF"));
			}, timeoutMs);
			this.child.once("exit", (code) => {
				clearTimeout(timer);
				resolveExit(code);
			});
		});
		this.child.stdin.end();
		return exit;
	}
}

async function main(): Promise<void> {
	mkdirSync(fixtureDir, { recursive: true });
	save("database-v5.json", JSON.parse(normalize(encode(populate()))));
	save("accepted-codecs.json", codecs());
	const wire = new Wire();
	const exchanges: unknown[] = [];
	const request = async (id: string, method: string, params?: unknown) => {
		const response = await wire.request(id, method, expand(params));
		exchanges.push(
			JSON.parse(normalize(encode({ id, method, params, response }))),
		);
		return response;
	};
	const call = (id: string, name: string, args?: unknown) =>
		request(id, "tools/call", {
			name,
			...(args === undefined ? {} : { arguments: args }),
		});
	let exitCode: number | null = null;
	try {
		await request("initialize-old", "initialize", {
			protocolVersion: "2024-11-05",
			capabilities: {},
			clientInfo: { name: "stgraph-rust-baseline", version: "1" },
		});
		wire.write({ jsonrpc: "2.0", method: "notifications/initialized" });
		const list = await request("tools-list", "tools/list");
		save("tools-list.json", list.result);
		const resources = await request("resources-list", "resources/list");
		save("resources-list.json", resources.result);
		await call("version", "get_version", {});
		await call("version-missing-arguments", "get_version");
		await call("version-unknown-field", "get_version", { unexpected: true });
		await call("version-null", "get_version", null);
		await request("unknown-method", "stgraph/unknown", {});
		await call("unknown-tool", "stgraph_unknown", {});
		for (const name of ["references", "reset_graph", "get_version"]) {
			await call(`${name}-arguments-omitted`, name);
			await call(`${name}-arguments-null`, name, null);
			await call(`${name}-arguments-string`, name, "invalid");
			await call(`${name}-arguments-array`, name, []);
		}
		for (const [kind, params] of [
			["string", "invalid"],
			["array", []],
		] as const) {
			const id = `tools-call-params-${kind}`;
			const before = wire.lines.length;
			wire.write({ jsonrpc: "2.0", id, method: "tools/call", params });
			await new Promise((resolveWait) => setTimeout(resolveWait, 1000));
			exchanges.push({
				id,
				method: "tools/call",
				params,
				observation: {
					observedForMs: 1000,
					receivedResponses: wire.lines
						.slice(before)
						.filter((line) => line.channel === "response")
						.map((line) => JSON.parse(line.line)),
				},
			});
			await call(`recovery-after-${id}`, "get_version", {});
		}
		for (const name of ["references", "call_hierarchy"]) {
			await call(`${name}-valid`, name, { entityName: "FB_Pump" });
			await call(`${name}-not-found`, name, { entityName: "Missing" });
			await call(`${name}-missing`, name, {});
			await call(`${name}-null`, name, { entityName: null });
			await call(`${name}-unknown-field`, name, {
				entityName: "FB_Pump",
				unexpected: true,
			});
			await call(`${name}-directory`, name, {
				entityName: "FB_Pump",
				directory: "$WORKSPACE",
			});
		}
		for (const direction of ["incoming", "outgoing", "both", null, "invalid"]) {
			await call(`hierarchy-direction-${direction}`, "call_hierarchy", {
				entityName: "FB_Pump",
				direction,
			});
		}
		for (const name of [
			"search",
			"health",
			"variable_flow",
			"fb_instances",
			"call_chain",
			"global_vars",
			"impact_analysis",
			"metrics",
			"state_machine",
			"data_flow_graph",
			"list_file_entities",
			"get_graph",
			"get_entity_source",
			"detect_code_clones",
		]) {
			await call(`${name}-fixture`, name, valid[name]);
		}
		for (const uri of [
			"st://files/list",
			"st://globals",
			"st://entity/FB_Pump",
			"st://calls/FB_Pump",
			"st://calls/PRG_Main",
			"st://calls/Missing",
			"st://calls/",
			"st://calls/FB%5FPump",
			"st://calls/FB+Pump",
			"st://calls/%FF",
			"st://unknown",
		]) {
			await request(`resource-${uri}`, "resources/read", { uri });
		}
		for (const view of [
			"full",
			"flat",
			"tree",
			"transitions",
			"dot",
			"mermaid",
			"unknown",
		]) {
			await request(`statechart-${view}`, "resources/read", {
				uri: `st://statechart/FB_Pump?view=${view}`,
			});
		}
		await call("reset-default", "reset_graph", {});
		await call("reset-false", "reset_graph", { force: false });
		await call("reset-null", "reset_graph", { force: null });
		await call("reset-true", "reset_graph", { force: true });
		await call("references-after-reset", "references", {
			entityName: "FB_Pump",
		});
		await request("files-after-reset", "resources/read", {
			uri: "st://files/list",
		});
		exitCode = await wire.stop();
	} finally {
		if (wire.child.exitCode === null) await wire.stop();
	}
	if (exitCode !== 0) throw new Error(`Baseline exit code ${exitCode}`);
	save("protocol.json", exchanges);
	const raw = wire.lines.map((line) => ({ session: "main", ...line }));
	const negotiations: unknown[] = [];
	for (const protocolVersion of ["2024-10-07", "1900-01-01"]) {
		const session = new Wire();
		try {
			const params = {
				protocolVersion,
				capabilities: {},
				clientInfo: { name: "stgraph-rust-baseline", version: "1" },
			};
			const response = await session.request(
				`initialize-${protocolVersion}`,
				"initialize",
				params,
			);
			session.write({ jsonrpc: "2.0", method: "notifications/initialized" });
			const sessionExit = await session.stop();
			if (sessionExit !== 0)
				throw new Error(`Negotiation baseline exited: ${sessionExit}`);
			negotiations.push({
				requestedProtocolVersion: protocolVersion,
				request: params,
				response,
				exitCode: sessionExit,
			});
			raw.push(
				...session.lines.map((line) => ({
					session: `negotiation-${protocolVersion}`,
					...line,
				})),
			);
		} finally {
			if (session.child.exitCode === null) await session.stop();
		}
	}
	save("negotiation.json", negotiations);
	writeFileSync(
		join(fixtureDir, "wire.jsonl"),
		raw.map((line) => JSON.stringify(line)).join("\n") + "\n",
	);
	const cliCases = [
		[],
		["--help"],
		["-h"],
		["help", "serve"],
		["serve", "--help"],
		["serve", "extra", "--help"],
		["serve", "--", "--help"],
		["help", "export-obsidian"],
		["version"],
		["--version"],
		["-v"],
		["version", "extra"],
		["missing"],
		["help", "missing"],
		["export-obsidian"],
		["export-obsidian", "ws", "vault", "--typo"],
	].filter((args) => args.length !== 0);
	save(
		"cli.json",
		cliCases.map((args) => {
			const result = spawnSync(
				process.execPath,
				[join(root, "src/index.ts"), ...args],
				{ cwd: workspace, encoding: "utf8", timeout: timeoutMs },
			);
			if (result.error) throw result.error;
			return {
				args,
				exitCode: result.status,
				stdout: normalize(result.stdout),
				stderr: normalize(result.stderr),
			};
		}),
	);
	const revision = spawnSync("git", ["rev-parse", "HEAD"], {
		cwd: root,
		encoding: "utf8",
	}).stdout.trim();
	const paths = ["src", "package.json", "bun.lock"];
	const compare = spawnSync(
		"git",
		["diff", "--exit-code", baseline, revision, "--", ...paths],
		{ cwd: root, encoding: "utf8" },
	);
	const cleanSource = spawnSync(
		"git",
		["diff", "--exit-code", "HEAD", "--", ...paths],
		{ cwd: root, encoding: "utf8" },
	);
	const tracked = spawnSync(
		"git",
		["ls-files", "src", "package.json", "bun.lock"],
		{ cwd: root, encoding: "utf8" },
	)
		.stdout.trim()
		.split("\n");
	const sourceHashes = tracked
		.filter((file) => !file.startsWith("src/ui/"))
		.map((path) => ({ path, sha256: sha256(readFileSync(join(root, path))) }));
	save("provenance.json", {
		formatVersion: 1,
		baselineRevision: baseline,
		captureRevision: revision,
		baselineSourceComparison:
			compare.status === 0 && cleanSource.status === 0
				? "Tracked src/package.json/bun.lock identical"
				: "Not established; inspect captureRevision and sourceHashes before comparing to the named baseline",
		trustRevision: "6666e94ca8231ba45d951137b086dabe9f1ab66b",
		runtime: {
			bun: Bun.version,
			platform: process.platform,
			architecture: process.arch,
		},
		captureMode:
			"Actual TypeScript entry under Bun, not a compiled baseline executable",
		workspaceNormalization:
			"Only the exact temporary workspace prefix is replaced by $WORKSPACE, including nested JSON strings; arrays/IDs/errors/capabilities are otherwise preserved.",
		seed: {
			source: "seed.json",
			sha256: sha256(readFileSync(join(fixtureDir, "seed.json"))),
		},
		coverage: {
			advertisedTools: 21,
			staticResources: 2,
			resourceTemplates: 3,
			executedTools: 18,
			excludedExecution: ["index", "batch_index", "obsidian_export"],
			exitCode,
		},
		sourceHashes,
	});
	console.log(
		`Captured baseline protocol, 21 codecs and v5 fixture into ${fixtureDir}`,
	);
}

try {
	await main();
} finally {
	rmSync(workspace, { recursive: true, force: true });
}
