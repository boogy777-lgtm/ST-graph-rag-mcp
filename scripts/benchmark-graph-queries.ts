import { spawn, spawnSync } from "node:child_process";
import { existsSync, writeFileSync } from "node:fs";
import { arch, cpus, platform } from "node:os";
import { join, resolve } from "node:path";
import { pathToFileURL } from "node:url";

type Edge = [string, string, string?];
type Scenario = {
	name: string;
	operation: "health" | "chain" | "descendants" | "impact";
	edges: Edge[];
	start: string;
	depth: number;
};
type Measurement = {
	status: "ok" | "timeout";
	result?: number;
	median_ms?: number;
	min_ms?: number;
	max_ms?: number;
	timeout_ms?: number;
	phase?: string;
	completed_samples?: number;
};

const args = process.argv.slice(2);
const root = resolve(import.meta.dir, "..");
const eventPrefix = "GRAPH_BENCH_EVENT ";

function option(name: string, fallback: string): string {
	const i = args.indexOf(name);
	return i < 0 ? fallback : (args[i + 1] ?? fallback);
}

function diamonds(layers: number, type = "CALLS"): Edge[] {
	const edges: Edge[] = [];
	for (let i = 0; i < layers; i++) {
		edges.push(
			[`join-${i}`, `left-${i}`, type],
			[`join-${i}`, `right-${i}`, type],
			[`left-${i}`, `join-${i + 1}`, type],
			[`right-${i}`, `join-${i + 1}`, type],
		);
	}
	return edges;
}

function dense(size: number, cyclic: boolean): Edge[] {
	const edges: Edge[] = [];
	for (let from = 0; from < size; from++) {
		for (let to = 0; to < size; to++) {
			if (from !== to && (cyclic || from < to)) {
				edges.push([String(from), String(to)]);
			}
		}
	}
	return edges;
}

function nodeIds(scenario: Scenario): Set<string> {
	const ids = new Set<string>();
	for (const [from, to] of scenario.edges) {
		ids.add(from);
		ids.add(to);
	}
	return ids;
}

const scenarios: Scenario[] = [
	{
		name: "health_diamonds_8",
		operation: "health",
		edges: diamonds(8),
		start: "join-0",
		depth: 50,
	},
	{
		name: "health_dag_12",
		operation: "health",
		edges: dense(12, false),
		start: "0",
		depth: 50,
	},
	{
		name: "health_cycle_3",
		operation: "health",
		edges: dense(3, true),
		start: "0",
		depth: 50,
	},
	{
		name: "call_chain_cycle_depth_12",
		operation: "chain",
		edges: dense(3, true),
		start: "0",
		depth: 12,
	},
	{
		name: "call_chain_cycle_depth_50",
		operation: "chain",
		edges: dense(3, true),
		start: "0",
		depth: 50,
	},
	{
		name: "inheritance_diamonds_12",
		operation: "descendants",
		edges: diamonds(12, "EXTENDS"),
		start: "join-12",
		depth: 50,
	},
	{
		name: "impact_diamonds_12",
		operation: "impact",
		edges: diamonds(12),
		start: "join-12",
		depth: 50,
	},
	{
		name: "impact_cycle_12",
		operation: "impact",
		edges: dense(12, true),
		start: "0",
		depth: 20,
	},
];

async function worker() {
	const [, repository, name, runsArg, warmupArg] = args;
	const scenario = scenarios.find((s) => s.name === name);
	if (!repository || !scenario)
		throw new Error("Missing benchmark worker arguments");
	const storage = (await import(
		pathToFileURL(join(repository, "src/storage/index.ts")).href
	)) as typeof import("../src/storage/index.js");
	const db = new storage.SQLiteDatabase(":memory:");
	db.initialize();
	const uow = new storage.UnitOfWork(db);
	db.transaction(() => {
		const nodes = nodeIds(scenario);
		for (const id of nodes) {
			uow.pou.insert({
				id,
				name: id,
				pou_type: "FUNCTION_BLOCK",
				file_path: `${id}.st`,
				start_line: 1,
				created_at: 1,
				updated_at: 1,
			});
		}
		for (const [
			i,
			[from_id, to_id, type = "CALLS"],
		] of scenario.edges.entries()) {
			uow.relationship.insert({
				id: String(i),
				from_id,
				to_id,
				type,
				file_path: `${from_id}.st`,
				line: 1,
			});
		}
	});
	const base = uow.metrics.getGraphHealth(
		() => uow.pou.countByType(),
		() => uow.relationship.countByType(),
		() => uow.file.count(),
	);
	const run = () => {
		switch (scenario.operation) {
			case "health":
				return uow.metrics.getGraphHealthExtended(
					base,
					() => undefined,
					() => undefined,
				).stats.maxCallDepth;
			case "chain":
				return uow.relationship.getRecursiveCallChain(
					scenario.start,
					scenario.depth,
				).length;
			case "descendants":
				return uow.relationship.getDescendants(scenario.start, scenario.depth)
					.length;
			case "impact":
				return uow.relationship.getTransitiveDependents(
					scenario.start,
					scenario.depth,
				).length;
		}
	};
	const runs = Number(runsArg);
	const warmup = Number(warmupArg);
	const times: number[] = [];
	let result = 0;
	for (let i = -warmup; i < runs; i++) {
		console.log(
			eventPrefix +
				JSON.stringify({
					event: "start",
					phase: i < 0 ? "warmup" : "measurement",
				}),
		);
		const at = performance.now();
		result = run();
		const elapsed = performance.now() - at;
		if (i >= 0) times.push(elapsed);
		console.log(
			eventPrefix +
				JSON.stringify({
					event: "sample",
					elapsed_ms: elapsed,
					measured: i >= 0,
				}),
		);
	}
	times.sort((a, b) => a - b);
	console.log(
		eventPrefix +
			JSON.stringify({
				event: "result",
				measurement: {
					status: "ok",
					result,
					median_ms: times[Math.floor(times.length / 2)],
					min_ms: times[0],
					max_ms: times.at(-1),
				},
			}),
	);
	db.close();
}

function measure(
	repository: string,
	scenario: Scenario,
	runs: number,
	warmup: number,
	timeout: number,
): Promise<Measurement> {
	return new Promise((resolveMeasurement, reject) => {
		const child = spawn(
			process.execPath,
			[
				import.meta.path,
				"--worker",
				repository,
				scenario.name,
				String(runs),
				String(warmup),
			],
			{ stdio: ["ignore", "pipe", "pipe"] },
		);
		let buffer = "";
		let errors = "";
		let phase = "setup";
		let completed = 0;
		let timedOut = false;
		let measurement: Measurement | undefined;
		const kill = () => {
			timedOut = true;
			child.kill("SIGKILL");
		};
		let timer = setTimeout(kill, 15_000);
		child.stdout.setEncoding("utf8");
		child.stderr.setEncoding("utf8");
		child.stderr.on("data", (text) => {
			errors += text;
		});
		child.stdout.on("data", (text: string) => {
			buffer += text;
			let newline = buffer.indexOf("\n");
			while (newline >= 0) {
				const line = buffer.slice(0, newline);
				buffer = buffer.slice(newline + 1);
				if (!line.startsWith(eventPrefix)) {
					newline = buffer.indexOf("\n");
					continue;
				}
				const event = JSON.parse(line.slice(eventPrefix.length)) as {
					event: string;
					phase?: string;
					measured?: boolean;
					measurement?: Measurement;
				};
				clearTimeout(timer);
				if (event.event === "start") {
					phase = event.phase ?? "query";
					timer = setTimeout(kill, timeout);
				} else {
					if (event.event === "sample" && event.measured) completed++;
					if (event.event === "result") measurement = event.measurement;
					timer = setTimeout(kill, 15_000);
				}
				newline = buffer.indexOf("\n");
			}
		});
		child.on("error", (error) => {
			clearTimeout(timer);
			reject(error);
		});
		child.on("close", (code) => {
			clearTimeout(timer);
			if (timedOut)
				return resolveMeasurement({
					status: "timeout",
					timeout_ms: phase === "setup" ? 15_000 : timeout,
					phase,
					completed_samples: completed,
				});
			if (code !== 0 || !measurement)
				return reject(
					new Error(
						`${scenario.name} failed in ${repository}: ${errors || `exit ${code}`}`,
					),
				);
			resolveMeasurement(measurement);
		});
	});
}

function revision(repository: string) {
	const git = (argv: string[]) =>
		spawnSync("git", ["-C", repository, ...argv], {
			encoding: "utf8",
		}).stdout.trim();
	return {
		path: repository,
		head: git(["rev-parse", "HEAD"]),
		tracked_dirty: git(["diff", "--name-only", "HEAD"]).length > 0,
		dirty: git(["status", "--porcelain"]).length > 0,
	};
}

async function main() {
	if (args.includes("--help")) {
		console.log(
			"bun scripts/benchmark-graph-queries.ts --baseline <git-worktree> [--runs 9] [--warmup 3] [--timeout-ms 3000] [--output result.json]",
		);
		return;
	}
	const baseline = resolve(
		option("--baseline", join(root, "..", "st-rag-baseline")),
	);
	if (!existsSync(join(baseline, "src/storage/index.ts")))
		throw new Error(
			"Baseline checkout not found; pass --baseline <git-worktree>",
		);
	const runs = Number(option("--runs", "9"));
	const warmup = Number(option("--warmup", "3"));
	const timeout = Number(option("--timeout-ms", "3000"));
	if (
		![runs, warmup, timeout].every(Number.isInteger) ||
		runs < 1 ||
		warmup < 0 ||
		timeout < 1
	)
		throw new Error(
			"Runs and timeout must be positive integers; warmup must be a nonnegative integer",
		);
	const results = [];
	for (const scenario of scenarios) {
		const before = await measure(baseline, scenario, runs, warmup, timeout);
		const after = await measure(root, scenario, runs, warmup, timeout);
		results.push({
			scenario: scenario.name,
			operation: scenario.operation,
			nodes: nodeIds(scenario).size,
			edges: scenario.edges.length,
			max_depth: scenario.depth,
			before,
			after,
		});
		console.error(
			`${scenario.name}: ${before.status === "ok" ? `${before.median_ms?.toFixed(3)} ms` : `timeout ${before.timeout_ms} ms`} -> ${after.status === "ok" ? `${after.median_ms?.toFixed(3)} ms` : `timeout ${after.timeout_ms} ms`}`,
		);
	}
	const report = JSON.stringify(
		{
			measured_at: new Date().toISOString(),
			bun: Bun.version,
			platform: platform(),
			architecture: arch(),
			cpu: cpus()[0]?.model,
			runs,
			warmup,
			per_query_timeout_ms: timeout,
			baseline: revision(baseline),
			current: revision(root),
			results,
		},
		null,
		2,
	);
	const output = option("--output", "");
	if (output) writeFileSync(resolve(output), `${report}\n`);
	console.log(report);
}

if (args[0] === "--worker") await worker();
else await main();
