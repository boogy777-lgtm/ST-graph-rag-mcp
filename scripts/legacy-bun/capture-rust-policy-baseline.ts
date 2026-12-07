import { spawnSync } from "node:child_process";
import { createHash } from "node:crypto";
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { handleGetGraph, handleSearch } from "../src/mcp/handlers/index.js";
import { parseResourceURI } from "../src/mcp/resources/index.js";
import { createMCPTools, shutdownSTIndexer } from "../src/mcp/st-tools.js";
import { STSQLiteManager } from "../src/st/index.js";

const root = resolve(import.meta.dir, "..");
const fixtures = join(root, "test/fixtures/rust-migration");
const baseline = "85296773d02bd1dd9ac0df482e27b785be55faa1";
const sourcePaths = [
	"src/mcp/handlers/schemas.ts",
	"src/mcp/handlers/core.ts",
	"src/mcp/handlers/sql-graph.ts",
	"src/mcp/resources/handlers.ts",
	"src/storage/graph-repository.ts",
	"src/storage/pou-repository.ts",
	"src/storage/type-repository.ts",
	"src/storage/field-repository.ts",
	"src/st/sqlite-manager.ts",
];
const comparison = spawnSync(
	"git",
	["diff", "--quiet", baseline, "--", "src", "package.json", "bun.lock"],
	{ cwd: root },
);
if (comparison.status !== 0)
	throw new Error("Policy capture sources differ from the pinned baseline");
const workspace = mkdtempSync(join(tmpdir(), "stgraph-policy-"));
const expand = (value: unknown): unknown => {
	if (typeof value === "string")
		return value.replaceAll("$WORKSPACE", workspace.replaceAll("\\", "/"));
	if (Array.isArray(value)) return value.map(expand);
	if (value && typeof value === "object")
		return Object.fromEntries(
			Object.entries(value).map(([key, item]) => [key, expand(item)]),
		);
	return value;
};
const normalize = (value: unknown): unknown =>
	JSON.parse(
		JSON.stringify(value)
			.replaceAll(workspace.replaceAll("\\", "\\\\"), "$WORKSPACE")
			.replaceAll(workspace.replaceAll("\\", "/"), "$WORKSPACE"),
	);
const { registry } = createMCPTools();
const numericInputs: Array<[string, string, Record<string, unknown>]> = [
	["search", "limit", { query: "Pump" }],
	["call_chain", "limit", { pouName: "FB_Pump" }],
	["call_chain", "maxDepth", { pouName: "FB_Pump" }],
	["global_vars", "limit", {}],
	["impact_analysis", "limit", { entityName: "FB_Pump" }],
	["metrics", "limit", {}],
	["get_graph", "limit", {}],
	["get_entity_source", "contextLines", { entityName: "FB_Pump" }],
	["detect_code_clones", "minVariables", {}],
	["batch_index", "maxFilesPerBatch", { statusOnly: true }],
];
const numericLiterals = [
	"missing",
	"null",
	'"1"',
	"true",
	"-1",
	"-0",
	"0",
	"0.5",
	"1",
	"1.0",
	"1e0",
	"100",
	"101",
	"9007199254740991",
	"9007199254740992",
	"1e20",
];
const numbers = numericInputs.map(([tool, field, required]) => ({
	tool,
	field,
	cases: numericLiterals.map((literal) => {
		const input =
			literal === "missing"
				? required
				: { ...required, [field]: JSON.parse(literal) };
		const parsed = registry.get(tool)!.inputSchema.safeParse(input);
		return {
			literal,
			input,
			outcome: parsed.success
				? { success: true, data: parsed.data }
				: { success: false, issues: parsed.error.issues },
		};
	}),
}));
const uriInputs = [
	"st://entity/FB%5FPump",
	"st://entity/A%2FB",
	"st://entity/A+B",
	"st://entity/A%2BB",
	"st://entity/%D0%9D%D0%B0%D1%81%D0%BE%D1%81",
	"st://entity/%F0%9F%9A%80",
	"st://entity/%",
	"st://entity/%GG",
	"st://entity/%FF",
	"st://entity/%ED%A0%80",
	"st://statechart/FB_Pump?view=flat&view=tree",
	"st://statechart/FB_Pump?view=full&v=dot",
	"st://statechart/FB_Pump?view=a+b",
	"st://statechart/FB_Pump?view=a%3Db",
	"st://statechart/FB_Pump?view=a=b",
	"st://statechart/FB_Pump?%76iew=flat",
	"st://statechart/FB_Pump?view=&v=tree",
	"st://statechart/FB_Pump?view=flat?ignored=1",
	"st://files/list?view=%FF",
	"st://entity/A//B",
	"st://entity/A%00B",
	"st://globals?x=a%2Bb",
];
const uris = uriInputs.map((uri) => {
	try {
		return { uri, outcome: { success: true, data: parseResourceURI(uri) } };
	} catch (error) {
		return {
			uri,
			outcome: {
				success: false,
				name: (error as Error).name,
				message: (error as Error).message,
			},
		};
	}
});
const store = new STSQLiteManager(
	join(workspace, ".code-graph-rag/st-graph.db"),
);
store.initialize();
try {
	const seed = JSON.parse(readFileSync(join(fixtures, "seed.json"), "utf8"));
	const db = store.getDb();
	db.transaction(() => {
		for (const [table, rows] of Object.entries(seed.tables) as Array<
			[string, Record<string, unknown>[]]
		>) {
			if (!/^st_[a-z_]+$/.test(table))
				throw new Error("Invalid table in fixture");
			for (const row of rows) {
				const columns = Object.keys(row);
				if (columns.some((name) => !/^[a-z_]+$/.test(name)))
					throw new Error("Invalid column in fixture");
				db.query(
					`INSERT INTO ${table} (${columns.join(",")}) VALUES (${columns.map(() => "?").join(",")})`,
				).run(
					...Object.values(
						expand(row) as Record<string, string | number | null>,
					),
				);
			}
		}
	})();
	const graphInputs = [
		{ limit: 1 },
		{ limit: 1, cursor: "1" },
		{ limit: 1, cursor: "2" },
		{ limit: 1, cursor: "3" },
		{ limit: 0 },
		{ limit: -1 },
		{ limit: 0.5 },
		{ limit: 1, cursor: "1tail" },
		{ limit: 1, cursor: "-1" },
		{ limit: 1, cursor: "1.5" },
		{ limit: 1, cursor: "1e2" },
		{ limit: 1, cursor: " " },
		{ limit: 1, cursor: "g1:1" },
		{ limit: 1, includeTypes: ["TYPE"] },
		{ limit: 1, includeTypes: [] },
	];
	const graph = [];
	for (const input of graphInputs) {
		try {
			graph.push({
				input,
				outcome: {
					success: true,
					data: await handleGetGraph(input, () => store),
				},
			});
		} catch (error) {
			graph.push({
				input,
				outcome: {
					success: false,
					name: (error as Error).name,
					message: (error as Error).message,
				},
			});
		}
	}
	const search = [];
	for (const query of ["pump", "Pump", "^FB_", "[", "%", "_"]) {
		for (const useRegex of [false, true])
			for (const caseSensitive of [false, true]) {
				const input = {
					query,
					useRegex,
					caseSensitive,
					limit: 1,
					directory: workspace,
				};
				search.push({ input, outcome: await handleSearch(input) });
			}
	}
	const result = normalize({
		formatVersion: 1,
		scope:
			"Actual baseline codec/URI/handler observations; target contract lives separately in target-contracts.json. No real LSP or runtime migration claim.",
		baseline,
		bun: Bun.version,
		platform: process.platform,
		sourceHashes: Object.fromEntries(
			sourcePaths.map((path) => [
				path,
				createHash("sha256")
					.update(readFileSync(join(root, path)))
					.digest("hex"),
			]),
		),
		numbers,
		uris,
		graph,
		search,
	});
	writeFileSync(
		join(fixtures, "policy-baseline.json"),
		`${JSON.stringify(result, null, 2)}\n`,
	);
	console.log(
		JSON.stringify({
			numbers: numbers.reduce((sum, item) => sum + item.cases.length, 0),
			uris: uris.length,
			graph: graph.length,
			search: search.length,
		}),
	);
} finally {
	await shutdownSTIndexer();
	store.close();
	rmSync(workspace, { recursive: true, force: true });
}
