import { afterEach, describe, expect, test } from "bun:test";
import { SQLiteDatabase, UnitOfWork } from "../src/storage/index.js";

type Edge = [from: string, to: string, line?: number, type?: string];
type CallRow = {
	from_id: string;
	to_id: string;
	file_path: string;
	line: number | null;
	depth: number;
};

const opened: SQLiteDatabase[] = [];

afterEach(() => {
	for (const db of opened.splice(0)) db.close();
});

function graph(edges: Edge[], isolated: string[] = []) {
	const db = new SQLiteDatabase(":memory:");
	opened.push(db);
	db.initialize();
	const uow = new UnitOfWork(db);
	db.transaction(() => {
		const nodes = new Set([
			...isolated,
			...edges.flatMap(([from, to]) => [from, to]),
		]);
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
		for (const [i, [from, to, line = 1, type = "CALLS"]] of edges.entries()) {
			uow.relationship.insert({
				id: `edge-${i}`,
				from_id: from,
				to_id: to,
				type,
				file_path: `${from}.st`,
				line,
			});
		}
	});
	return {
		db,
		uow,
		depth() {
			const base = uow.metrics.getGraphHealth(
				() => uow.pou.countByType(),
				() => uow.relationship.countByType(),
				() => uow.file.count(),
			);
			return uow.metrics.getGraphHealthExtended(
				base,
				() => undefined,
				() => undefined,
			).stats.maxCallDepth;
		},
		chain(from: string, depth: number) {
			return uow.relationship.getRecursiveCallChain(
				from,
				depth,
			) as unknown as CallRow[];
		},
	};
}

function legacyDepth(db: SQLiteDatabase): number {
	return db.raw
		.query<{ depth: number }, []>(`
		WITH RECURSIVE paths (to_id, depth) AS (
			SELECT to_id, 1 FROM st_relationships WHERE type = 'CALLS'
			UNION ALL
			SELECT r.to_id, p.depth + 1
			FROM paths p JOIN st_relationships r ON r.from_id = p.to_id
			WHERE r.type = 'CALLS' AND p.depth < 50
		)
		SELECT COALESCE(MAX(depth), 0) as depth FROM paths
	`)
		.get()!.depth;
}

function legacyChain(
	db: SQLiteDatabase,
	from: string,
	depth: number,
): CallRow[] {
	return db.raw
		.query<CallRow, [string, number]>(`
		WITH RECURSIVE paths AS (
			SELECT from_id, to_id, file_path, line, 1 as depth
			FROM st_relationships WHERE type = 'CALLS' AND from_id = ?
			UNION ALL
			SELECT r.from_id, r.to_id, r.file_path, r.line, p.depth + 1
			FROM paths p JOIN st_relationships r ON r.from_id = p.to_id
			WHERE r.type = 'CALLS' AND p.depth < ?
		)
		SELECT DISTINCT * FROM paths
		ORDER BY depth, from_id, to_id, file_path, line
	`)
		.all(from, depth);
}

function diamonds(layers: number): Edge[] {
	const edges: Edge[] = [];
	for (let i = 0; i < layers; i++) {
		edges.push(
			[`join-${i}`, `left-${i}`],
			[`join-${i}`, `right-${i}`],
			[`left-${i}`, `join-${i + 1}`],
			[`right-${i}`, `join-${i + 1}`],
		);
	}
	return edges;
}

describe("bounded call graph analysis", () => {
	test("empty graphs and non-call edges have zero call depth", () => {
		expect(graph([]).depth()).toBe(0);
		expect(graph([], ["isolated"]).depth()).toBe(0);
		expect(graph([["a", "b", 1, "USES_TYPE"]]).depth()).toBe(0);
	});

	test("DAG depth counts edges, includes disconnected components, and caps at 50", () => {
		expect(
			graph([
				["a", "b"],
				["x", "y"],
				["y", "z"],
			]).depth(),
		).toBe(2);
		const chain: Edge[] = Array.from({ length: 70 }, (_, i) => [
			`n-${i}`,
			`n-${i + 1}`,
		]);
		expect(graph(chain.slice(0, 49)).depth()).toBe(49);
		expect(graph(chain).depth()).toBe(50);
	});

	test("parallel call sites do not increase graph depth", () => {
		const g = graph([
			["a", "b", 1],
			["a", "b", 2],
			["b", "c"],
		]);
		expect(g.depth()).toBe(2);
		expect(g.depth()).toBe(legacyDepth(g.db));
	});

	test("DAG depths match the original traversal for deterministic varied graphs", () => {
		let seed = 0x5eed;
		for (let sample = 0; sample < 20; sample++) {
			const edges: Edge[] = [];
			for (let from = 0; from < 9; from++) {
				for (let to = from + 1; to < 9; to++) {
					seed = (Math.imul(seed, 1664525) + 1013904223) >>> 0;
					if (seed % 3 === 0) edges.push([`${from}`, `${to}`]);
				}
			}
			const g = graph(edges);
			expect(g.depth()).toBe(legacyDepth(g.db));
		}
	});

	test("self-recursion and disconnected cycles retain capped-walk depth 50", () => {
		const self = graph([["a", "a"]]);
		expect(self.depth()).toBe(50);
		expect(self.depth()).toBe(legacyDepth(self.db));
		expect(
			graph([
				["root", "leaf"],
				["x", "y"],
				["y", "x"],
			]).depth(),
		).toBe(50);
	});

	test("dense cycles and branching diamonds complete without enumerating paths", () => {
		const dense: Edge[] = [];
		for (let from = 0; from < 60; from++) {
			for (let to = 0; to < 60; to++) {
				if (from !== to) dense.push([`${from}`, `${to}`]);
			}
		}
		expect(graph(dense).depth()).toBe(50);
		expect(graph(diamonds(24)).depth()).toBe(48);
	});

	test("later mutations are reflected without stale graph results", () => {
		const g = graph([
			["a", "b"],
			["b", "a"],
			["b", "c"],
		]);
		expect(g.depth()).toBe(50);
		g.uow.relationship.deleteByFile("b.st");
		expect(g.depth()).toBe(1);
	});
});

describe("recursive call chains", () => {
	test("keeps distinct call sites and depths, but not duplicate paths to a call", () => {
		const g = graph([
			["a", "b"],
			["a", "c"],
			["b", "d"],
			["c", "d"],
			["d", "e", 10],
			["d", "e", 20],
			["a", "d", 30],
		]);
		const rows = g.chain("a", 4);
		expect(rows).toEqual(legacyChain(g.db, "a", 4));
		expect(rows.filter((r) => r.from_id === "d" && r.depth === 3)).toHaveLength(
			2,
		);
		expect(rows.filter((r) => r.from_id === "d" && r.depth === 2)).toHaveLength(
			2,
		);
	});

	test("only follows outgoing CALLS, including ids containing SQL wildcard characters", () => {
		const g = graph([
			["root,_%", "a"],
			["a", "b"],
			["other", "root,_%"],
			["root,_%", "type", 1, "USES_TYPE"],
			["unrelated", "leaf"],
		]);
		expect(
			g.chain("root,_%", 10).map((r) => [r.from_id, r.to_id, r.depth]),
		).toEqual([
			["root,_%", "a", 1],
			["a", "b", 2],
		]);
		expect(g.chain("missing", 10)).toEqual([]);
	});

	test("retains the depth boundary, including the existing direct-call minimum", () => {
		const g = graph([
			["a", "b"],
			["b", "c"],
			["c", "d"],
		]);
		for (const depth of [-1, 0, 1, 1.5, 2, 3]) {
			expect(g.chain("a", depth)).toEqual(legacyChain(g.db, "a", depth));
		}
	});

	test("retains cycle depths while bounding rows by call sites times depth", () => {
		const edges: Edge[] = [
			["a", "b"],
			["a", "c"],
			["b", "a"],
			["b", "c"],
			["c", "a"],
			["c", "b"],
		];
		const g = graph(edges);
		expect(g.chain("a", 5)).toEqual(legacyChain(g.db, "a", 5));
		const rows = g.chain("a", 50);
		expect(rows).toHaveLength(294);
		expect(rows.length).toBeLessThanOrEqual(edges.length * 50);
		expect(Math.max(...rows.map((r) => r.depth))).toBe(50);
	});

	test("a layered diamond emits each edge once at its reachable depth", () => {
		const edges = diamonds(24);
		const rows = graph(edges).chain("join-0", 50);
		expect(rows).toHaveLength(edges.length);
		expect(Math.max(...rows.map((r) => r.depth))).toBe(48);
	});

	test("rejects non-finite depth instead of allowing an unbounded recursive query", () => {
		const g = graph([["a", "a"]]);
		for (const depth of [
			Number.NaN,
			Number.POSITIVE_INFINITY,
			Number.NEGATIVE_INFINITY,
		]) {
			expect(() => g.chain("a", depth)).toThrow(RangeError);
		}
	});
});

describe("inheritance traversal", () => {
	test("ancestors follow child to parent and descendants follow parent to child", () => {
		const g = graph([
			["child", "parent", 1, "EXTENDS"],
			["parent", "grandparent", 1, "EXTENDS"],
			["sibling", "parent", 1, "EXTENDS"],
			["child", "unrelated", 1, "CALLS"],
		]);
		expect(
			g.uow.relationship.getAncestors("child", 20).map((r) => [r.id, r.depth]),
		).toEqual([
			["parent", 1],
			["grandparent", 2],
		]);
		expect(
			g.uow.relationship
				.getDescendants("grandparent", 20)
				.map((r) => [r.id, r.depth]),
		).toEqual([
			["parent", 1],
			["child", 2],
			["sibling", 2],
		]);
		expect(g.uow.relationship.getAncestors("child", 1)).toHaveLength(1);
		expect(g.uow.relationship.getDescendants("grandparent", 1)).toHaveLength(1);
	});

	test("diamonds and cycles emit at most one row per node and depth", () => {
		const edges = diamonds(24).map(
			([from, to]): Edge => [from, to, 1, "EXTENDS"],
		);
		const g = graph(edges);
		expect(g.uow.relationship.getAncestors("join-0", 50)).toHaveLength(72);
		expect(g.uow.relationship.getDescendants("join-24", 50)).toHaveLength(72);
		const cyclic = graph([
			["a", "b", 1, "EXTENDS"],
			["a", "c", 1, "EXTENDS"],
			["b", "a", 1, "EXTENDS"],
			["b", "c", 1, "EXTENDS"],
			["c", "a", 1, "EXTENDS"],
			["c", "b", 1, "EXTENDS"],
		]);
		expect(cyclic.uow.relationship.getAncestors("a", 50)).toHaveLength(149);
		expect(cyclic.uow.relationship.getDescendants("a", 50)).toHaveLength(149);
	});

	test("rejects non-finite depth for both directions", () => {
		const g = graph([]);
		expect(() => g.uow.relationship.getAncestors("a", Infinity)).toThrow(
			RangeError,
		);
		expect(() => g.uow.relationship.getDescendants("a", NaN)).toThrow(
			RangeError,
		);
	});
});

describe("transitive impact traversal", () => {
	test("returns the minimum depth of each dependent and relationship type", () => {
		const g = graph([
			["a", "root", 1, "CALLS"],
			["a", "root", 2, "CALLS"],
			["b", "root", 1, "CALLS"],
			["a", "b", 1, "USES_TYPE"],
			["c", "a", 1, "CALLS"],
			["c", "b", 1, "CALLS"],
			["d", "c", 1, "USES_TYPE"],
		]);
		expect(
			g.uow.relationship
				.getTransitiveDependents("root", 20)
				.map((r) => [r.id, r.rel_type, r.depth]),
		).toEqual([
			["a", "CALLS", 1],
			["b", "CALLS", 1],
			["a", "USES_TYPE", 2],
			["c", "CALLS", 2],
			["d", "USES_TYPE", 3],
		]);
		expect(g.uow.relationship.getTransitiveDependents("root", 1)).toHaveLength(
			2,
		);
	});

	test("allows CONTAINS only on the first step and excludes the starting entity", () => {
		const g = graph([
			["a", "root", 1, "CONTAINS"],
			["blocked", "a", 1, "CONTAINS"],
			["c", "a", 1, "CALLS"],
			["d", "c", 1, "USES_TYPE"],
			["root", "c", 1, "CALLS"],
			["root", "root", 1, "CALLS"],
		]);
		expect(
			g.uow.relationship
				.getTransitiveDependents("root", 20)
				.map((r) => [r.id, r.rel_type, r.depth]),
		).toEqual([
			["a", "CONTAINS", 1],
			["c", "CALLS", 2],
			["d", "USES_TYPE", 3],
		]);
	});

	test("works when the starting entity is a type, not a POU", () => {
		const g = graph([["upstream", "caller"]]);
		g.uow.type.insert({
			id: "type",
			name: "type",
			type_kind: "STRUCT",
			file_path: "type.st",
			start_line: 1,
			created_at: 1,
		});
		g.uow.relationship.insert({
			id: "caller-type",
			from_id: "caller",
			to_id: "type",
			type: "USES_TYPE",
			file_path: "caller.st",
			line: 1,
		});
		expect(
			g.uow.relationship
				.getTransitiveDependents("type", 20)
				.map((r) => [r.id, r.depth]),
		).toEqual([
			["caller", 1],
			["upstream", 2],
		]);
	});

	test("dense cycles and deep diamonds visit each dependent once per type", () => {
		const dense: Edge[] = [];
		for (let from = 0; from < 40; from++) {
			for (let to = 0; to < 40; to++) {
				if (from !== to) dense.push([`${from}`, `${to}`]);
			}
		}
		const cyclic = graph(dense).uow.relationship.getTransitiveDependents(
			"0",
			1_000_000,
		);
		expect(cyclic).toHaveLength(39);
		expect(cyclic.every((r) => r.depth === 1)).toBe(true);
		const diamond = graph(
			diamonds(24),
		).uow.relationship.getTransitiveDependents("join-24", 50);
		expect(diamond).toHaveLength(72);
		expect(diamond.find((r) => r.id === "join-0")?.depth).toBe(48);
	});

	test("batches wide frontiers without changing depths or dropping edges", () => {
		const edges: Edge[] = [];
		for (let i = 0; i < 1_100; i++) {
			edges.push([`first-${i}`, "root"], [`second-${i}`, `first-${i}`]);
		}
		const rows = graph(edges).uow.relationship.getTransitiveDependents(
			"root",
			2,
		);
		expect(rows).toHaveLength(2_200);
		expect(rows.filter((r) => r.depth === 1)).toHaveLength(1_100);
		expect(rows.filter((r) => r.depth === 2)).toHaveLength(1_100);
	});

	test("uses exact entity keys and rejects non-finite depth", () => {
		const g = graph([
			["a,_%", "root"],
			["b", "a,_%"],
		]);
		expect(
			g.uow.relationship.getTransitiveDependents("root", 10).map((r) => r.id),
		).toEqual(["a,_%", "b"]);
		expect(g.uow.relationship.getTransitiveDependents("missing", 10)).toEqual(
			[],
		);
		expect(() =>
			g.uow.relationship.getTransitiveDependents("root", Infinity),
		).toThrow(RangeError);
	});
});
