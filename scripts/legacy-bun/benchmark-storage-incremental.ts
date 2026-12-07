import { mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import {
	type STPOU,
	type STRelationship,
	STSQLiteManager,
	type STType,
	type STVariable,
} from "../src/st/sqlite-manager.js";

function argument(name: string, fallback: string): string {
	return (
		process.argv
			.find((arg) => arg.startsWith(`--${name}=`))
			?.split("=")
			.slice(1)
			.join("=") ?? fallback
	);
}

const background = Number(argument("background", "10000"));
const iterations = Number(argument("iterations", "50"));
const label = argument("label", "working-tree");
if (
	!Number.isInteger(background) ||
	background < 1 ||
	!Number.isInteger(iterations) ||
	iterations < 1
) {
	throw new Error("background and iterations must be positive integers");
}

function makePou(file: string, name: string, revision = 1): STPOU {
	return {
		id: `st:${file}:${name}`,
		name,
		pou_type: "FUNCTION_BLOCK",
		file_path: file,
		start_line: 1,
		end_line: 20,
		signature: `revision-${revision}`,
		created_at: 1,
		updated_at: revision,
	};
}

const root = mkdtempSync(join(tmpdir(), "st-storage-benchmark-"));
const manager = new STSQLiteManager(join(root, "graph.db"));
const file = "changed.st";
const pous = Array.from({ length: 4 }, (_, index) =>
	makePou(file, `Changed${index}`),
);
const types: STType[] = Array.from({ length: 2 }, (_, index) => ({
	id: `st:type:${file}:Data${index}`,
	name: `Data${index}`,
	type_kind: "STRUCT",
	file_path: file,
	start_line: 25 + index * 5,
	end_line: 29 + index * 5,
	definition: "STRUCT value : INT; END_STRUCT",
	created_at: 1,
}));
const variables: STVariable[] = pous.flatMap((owner) =>
	Array.from({ length: 4 }, (_, index) => ({
		id: `var:${owner.id}:${index}`,
		pou_id: owner.id,
		name: `value${index}`,
		direction: "VAR_INPUT",
		var_type: "INT",
	})),
);
const relationships: STRelationship[] = pous.flatMap((owner, index) => [
	{
		id: `rel:${owner.id}:type`,
		from_id: owner.id,
		to_id: types[index % types.length].id,
		type: "USES",
		file_path: file,
	},
	{
		id: `rel:${owner.id}:external`,
		from_id: owner.id,
		to_id: `st:background-0.st:Background0`,
		type: "CALLS",
		file_path: file,
	},
]);

function write(revision: number): void {
	const skipped = manager.bulkInsertFileData(
		file,
		`revision-${revision}`,
		pous.map((owner) => ({
			...owner,
			signature: `revision-${revision}`,
			updated_at: revision,
		})),
		[],
		variables,
		types,
		relationships,
		[],
	);
	if (skipped.skippedVars || skipped.skippedRels || skipped.skippedFields) {
		throw new Error(`Unexpected skipped entities: ${JSON.stringify(skipped)}`);
	}
}

try {
	manager.initialize();
	manager.transaction(() => {
		for (let index = 0; index < background; index++) {
			const backgroundFile = `background-${index}.st`;
			manager.insertPOU(makePou(backgroundFile, `Background${index}`));
			if (index % 4 === 0) {
				manager.insertType({
					id: `st:type:${backgroundFile}:BackgroundType${index}`,
					name: `BackgroundType${index}`,
					type_kind: "STRUCT",
					file_path: backgroundFile,
					start_line: 25,
					end_line: 30,
					created_at: 1,
				});
			}
			manager.upsertFile({
				path: backgroundFile,
				hash: "unchanged",
				last_indexed: 1,
				pou_count: 1,
				var_count: 0,
			});
		}
	});
	for (let revision = 0; revision < 5; revision++) write(revision);
	const samples: number[] = [];
	for (let iteration = 0; iteration < iterations; iteration++) {
		const start = performance.now();
		write(iteration + 5);
		samples.push(performance.now() - start);
	}
	const sorted = [...samples].sort((a, b) => a - b);
	const median = sorted[Math.floor(sorted.length / 2)];
	const counts = manager
		.getDb()
		.query(`SELECT
		(SELECT COUNT(*) FROM st_pous) AS pous,
		(SELECT COUNT(*) FROM st_types) AS types,
		(SELECT COUNT(*) FROM st_variables) AS variables,
		(SELECT COUNT(*) FROM st_relationships) AS relationships`)
		.get() as {
		pous: number;
		types: number;
		variables: number;
		relationships: number;
	};
	if (
		counts.pous !== background + 4 ||
		counts.types !== Math.ceil(background / 4) + 2 ||
		counts.variables !== 16 ||
		counts.relationships !== 8
	) {
		throw new Error(`Unexpected final graph: ${JSON.stringify(counts)}`);
	}
	console.log(
		JSON.stringify({
			benchmark: "single-file-storage-update",
			label,
			bun: Bun.version,
			platform: process.platform,
			backgroundPous: background,
			backgroundTypes: Math.ceil(background / 4),
			changedFile: { pous: 4, types: 2, variables: 16, relationships: 8 },
			iterations,
			warmupIterations: 5,
			medianMs: median,
			p95Ms:
				sorted[
					Math.min(sorted.length - 1, Math.ceil(sorted.length * 0.95) - 1)
				],
			totalMs: samples.reduce((sum, duration) => sum + duration, 0),
			finalCounts: counts,
			samplesMs: samples,
		}),
	);
} finally {
	manager.close();
	rmSync(root, { recursive: true, force: true });
}
