import { afterEach, describe, expect, test } from "bun:test";
import { Database } from "bun:sqlite";
import { existsSync, mkdtempSync, renameSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { referenceFileKey } from "../src/storage/index.js";
import {
	INDEX_FORMAT_VERSION,
	STSQLiteManager,
	type STPOU,
	type STRelationship,
	type STSymbolicReference,
	type STType,
	type STVariable,
} from "../src/st/sqlite-manager.js";

const managers: STSQLiteManager[] = [];
const directories: string[] = [];

afterEach(() => {
	for (const manager of managers.splice(0)) manager.close();
	for (const directory of directories.splice(0)) {
		rmSync(directory, { recursive: true, force: true });
	}
});

function open(path = ":memory:"): STSQLiteManager {
	const manager = new STSQLiteManager(path);
	manager.initialize();
	managers.push(manager);
	return manager;
}

function tempDirectory(): string {
	const path = mkdtempSync(join(tmpdir(), "st-storage-incremental-"));
	directories.push(path);
	return path;
}

function pou(file: string, name: string, change = 1): STPOU {
	return {
		id: `st:${file}:${name}`,
		name,
		pou_type: "FUNCTION_BLOCK",
		file_path: file,
		start_line: 1,
		end_line: 10 + change,
		signature: `body-${change}`,
		created_at: change,
		updated_at: change,
	};
}

function type(file: string, name: string, change = 1): STType {
	return {
		id: `st:type:${file}:${name}`,
		name,
		type_kind: "STRUCT",
		file_path: file,
		start_line: 12,
		end_line: 18,
		definition: `type-${change}`,
		created_at: change,
	};
}

function variable(parent: STPOU, name = "value"): STVariable {
	return {
		id: `${parent.id}:${name}`,
		pou_id: parent.id,
		name,
		direction: "VAR_INPUT",
		var_type: "INT",
	};
}

function reference(
	owner: STPOU,
	target: string,
	targetKind: STSymbolicReference["target_kind"] = "pou",
	targetFile?: string,
): STSymbolicReference {
	return {
		id: `ref:${owner.id}:${target}`,
		from_id: owner.id,
		target_name: target,
		target_kind: targetKind,
		target_file: targetFile,
		type: targetKind === "type" ? "USES" : "CALLS",
		file_path: owner.file_path,
		line: 7,
	};
}

function save(
	manager: STSQLiteManager,
	file: string,
	pous: STPOU[],
	types: STType[] = [],
	references: STSymbolicReference[] = [],
	relationships: STRelationship[] = [],
	variables: STVariable[] = [],
	hash = "content",
) {
	return manager.bulkInsertFileData(
		file,
		hash,
		pous,
		[],
		variables,
		types,
		relationships,
		[],
		references,
	);
}

function snapshot(manager: STSQLiteManager, includeTimes = false) {
	const tables = [
		"st_pous", "st_types", "st_variables", "st_variable_lists", "st_fields",
		"st_relationships", "st_symbolic_references", "st_files", "st_diagnostics",
	];
	return Object.fromEntries(tables.map((table) => [
		table,
		(manager.getDb().query(`SELECT * FROM ${table} ORDER BY 1`).all() as Record<string, unknown>[])
			.map((row) => Object.fromEntries(Object.entries(row).filter(([key]) =>
				includeTimes || !["created_at", "updated_at", "last_indexed"].includes(key)))),
	]));
}

describe("incremental storage", () => {
	test("close finalizes prepared statements and releases SQLite files synchronously", () => {
		const directory = tempDirectory();
		const path = join(directory, "graph.db");
		const manager = open(path);
		manager.setMeta("close-test", "persisted");
		const raw = manager.getDb() as Database;
		const prepared = raw.prepare("SELECT value FROM st_meta WHERE key = ?");
		const cached = Array.from({ length: 25 }, (_, i) =>
			raw.query(`SELECT value, ${i} AS ordinal FROM st_meta WHERE key = 'close-test'`),
		);
		expect(prepared.get("close-test")).toEqual({ value: "persisted" });
		for (const statement of cached) statement.get();
		manager.getGraphHealth();
		expect(existsSync(`${path}-wal`)).toBe(true);
		expect(existsSync(`${path}-shm`)).toBe(true);

		manager.close();

		expect(existsSync(`${path}-wal`)).toBe(false);
		expect(existsSync(`${path}-shm`)).toBe(false);
		expect(() => prepared.get("close-test")).toThrow("Database has closed");
		for (const statement of cached) {
			expect(() => statement.get()).toThrow("Database has closed");
			statement.finalize();
		}
		prepared.finalize();
		expect(() => manager.close()).not.toThrow();
		renameSync(path, `${path}.closed`);
		rmSync(directory, { recursive: true, force: true });
		expect(existsSync(directory)).toBe(false);
	});

	test("retains incoming POU and TYPE edges when stable definitions are updated", () => {
		const manager = open();
		const target = pou("target.st", "Target");
		const data = type("target.st", "Data");
		const caller = pou("caller.st", "Caller");
		save(manager, target.file_path, [target], [data]);
		const edges: STRelationship[] = [target.id, data.id].map((toId) => ({
			id: `direct:${toId}`, from_id: caller.id, to_id: toId,
			type: "USES", file_path: caller.file_path,
		}));
		save(manager, caller.file_path, [caller], [], [], edges);
		save(manager, target.file_path, [pou("target.st", "Target", 2)], [type("target.st", "Data", 2)]);
		expect(manager.getRelationshipsByEntityId(caller.id)).toHaveLength(2);
		expect(manager.getPOUById(target.id)?.signature).toBe("body-2");
		expect(manager.getPOUById(target.id)?.created_at).toBe(1);
		expect(manager.getTypeById(data.id)?.created_at).toBe(1);
	});

	test("resolves durable forward references when a later file arrives", () => {
		const path = join(tempDirectory(), "graph.db");
		let manager = open(path);
		const caller = pou("caller.st", "Caller");
		const target = pou("later.st", "Later");
		save(manager, caller.file_path, [caller], [], [reference(caller, "later")]);
		const indexedAt = manager.getFileByPath(caller.file_path)?.last_indexed;
		expect(manager.getOutgoingCalls(caller.id)).toEqual([]);
		manager.close();
		manager = open(path);
		save(manager, target.file_path, [target]);
		expect(manager.getOutgoingCalls(caller.id).map((edge) => edge.to_id)).toEqual([target.id]);
		expect(manager.getFileByPath(caller.file_path)?.last_indexed).toBe(indexedAt);
	});

	test("updates only symbolic references affected by changed definitions", () => {
		const manager = open();
		const target = pou("target.st", "Target");
		const caller = pou("caller.st", "Caller");
		save(manager, target.file_path, [target]);
		save(manager, caller.file_path, [caller], [], [reference(caller, target.name)]);
		manager.getDb().exec(`CREATE TRIGGER forbid_foreign_edge_update
			BEFORE UPDATE ON st_relationships WHEN OLD.file_path = 'caller.st'
			BEGIN SELECT RAISE(ABORT, 'foreign edge rewritten'); END;`);
		expect(() => save(manager, target.file_path, [pou("target.st", "Target", 2)])).not.toThrow();
		expect(manager.getOutgoingCalls(caller.id)).toHaveLength(1);
	});

	test("withdraws edges on rename/delete and restores them when a definition returns", () => {
		const manager = open();
		const target = pou("target.st", "Target");
		const caller = pou("caller.st", "Caller");
		save(manager, target.file_path, [target]);
		save(manager, caller.file_path, [caller], [], [reference(caller, "Target")]);
		save(manager, target.file_path, [pou("target.st", "Renamed")]);
		expect(manager.getOutgoingCalls(caller.id)).toEqual([]);
		expect(manager.getDb().query("SELECT COUNT(*) AS count FROM st_symbolic_references").get().count).toBe(1);
		save(manager, target.file_path, [target]);
		expect(manager.getOutgoingCalls(caller.id)).toHaveLength(1);
		manager.deleteFileData(target.file_path);
		expect(manager.getOutgoingCalls(caller.id)).toEqual([]);
		save(manager, "new-target.st", [pou("new-target.st", "Target")]);
		expect(manager.getOutgoingCalls(caller.id)[0]?.to_id).toBe("st:new-target.st:Target");
	});

	test("handles same-ID rename and reports ambiguity instead of binding a random target", () => {
		const manager = open();
		const first = pou("a.st", "Target");
		const second = pou("b.st", "Target");
		const caller = pou("caller.st", "Caller");
		save(manager, first.file_path, [first]);
		save(manager, caller.file_path, [caller], [], [reference(caller, "Target")]);
		save(manager, second.file_path, [second]);
		expect(manager.getOutgoingCalls(caller.id)).toEqual([]);
		save(manager, second.file_path, [{ ...second, name: "Renamed" }]);
		expect(manager.getOutgoingCalls(caller.id)[0]?.to_id).toBe(first.id);
		save(manager, first.file_path, [{ ...first, name: "RenamedToo" }]);
		expect(manager.getOutgoingCalls(caller.id)).toEqual([]);
	});

	test("prefers same-file definitions and honors pinned target files and kinds", () => {
		const manager = open();
		const remote = pou("remote.st", "Target");
		const local = pou("local.st", "Target");
		const localType = type("local.st", "Shared");
		const remotePou = pou("remote.st", "Shared");
		const caller = pou("local.st", "Caller");
		save(manager, remote.file_path, [remote, remotePou]);
		const localRef = reference(caller, "Target");
		const pinned = { ...localRef, id: "pinned", target_file: "remote.st" };
		const missingPin = { ...localRef, id: "missing-pin", target_file: "absent.st" };
		const anyRef = reference(caller, "Shared", "any");
		const pouOnly = { ...anyRef, id: "pou-only", target_kind: "pou" as const };
		save(manager, caller.file_path, [caller, local], [localType], [localRef, pinned, missingPin, anyRef, pouOnly]);
		const edges = new Map(manager.getRelationshipsByEntityId(caller.id).map((edge) => [edge.id, edge.to_id]));
		expect(edges.get(localRef.id)).toBe(local.id);
		expect(edges.get(pinned.id)).toBe(remote.id);
		expect(edges.has(missingPin.id)).toBe(false);
		expect(edges.get(anyRef.id)).toBe(localType.id);
		expect(edges.get(pouOnly.id)).toBe(remotePou.id);
	});

	test("keeps incremental state equivalent to rebuilding the final files", () => {
		const incremental = open();
		const fresh = open();
		const caller = pou("caller.st", "Caller");
		const old = pou("target.st", "Old");
		const target = pou("target.st", "Target", 2);
		const refs = [reference(caller, target.name)];
		save(incremental, caller.file_path, [caller], [], refs);
		save(incremental, old.file_path, [old], [type(old.file_path, "Removed")]);
		save(incremental, target.file_path, [target], [], [], [], [variable(target)], "new");
		save(fresh, target.file_path, [target], [], [], [], [variable(target)], "new");
		save(fresh, caller.file_path, [caller], [], refs);
		expect(snapshot(incremental)).toEqual(snapshot(fresh));
	});

	test("rolls back all file changes on an unexpected SQL error", () => {
		const manager = open();
		const target = pou("target.st", "Target");
		const caller = pou("caller.st", "Caller");
		save(manager, target.file_path, [target], [type(target.file_path, "Data")]);
		save(manager, caller.file_path, [caller], [], [reference(caller, "Target")]);
		const before = snapshot(manager, true);
		const duplicate = variable(target);
		expect(() => save(manager, target.file_path, [pou("target.st", "Target", 2)], [], [], [], [duplicate, duplicate], "failed"))
			.toThrow();
		expect(snapshot(manager, true)).toEqual(before);
	});

	test("rejects foreign ID collisions and duplicate definition IDs atomically", () => {
		const manager = open();
		const target = pou("target.st", "Target");
		save(manager, target.file_path, [target]);
		const before = snapshot(manager, true);
		expect(() => save(manager, "other.st", [{ ...target, file_path: "other.st" }])).toThrow("belongs to another file");
		expect(() => save(manager, target.file_path, [target, target])).toThrow("Duplicate entity ID");
		expect(snapshot(manager, true)).toEqual(before);
	});

	test("counts missing foreign keys explicitly without accepting unexpected DB errors", () => {
		const manager = open();
		const owner = pou("owner.st", "Owner");
		const result = manager.bulkInsertFileData(owner.file_path, "content", [owner], [], [
			{ ...variable(owner), pou_id: "missing-pou" },
		], [], [{
			id: "missing-relationship", from_id: owner.id, to_id: "missing-type", type: "USES", file_path: owner.file_path,
		}], [{
			id: "missing-field", parent_type_id: "missing-type", name: "value", field_type: "INT", file_path: owner.file_path,
		}], [reference(owner, "NotYetIndexed")]);
		expect(result).toEqual({ skippedVars: 1, skippedRels: 1, skippedFields: 1 });
		expect(manager.getFileByPath(owner.file_path)?.var_count).toBe(0);
		expect(manager.getDb().query("SELECT COUNT(*) AS count FROM st_symbolic_references").get().count).toBe(1);
	});

	test("deletes removed file dependents, diagnostics, fields and global lists", () => {
		const manager = open();
		const directory = tempDirectory();
		const removedFile = join(directory, "removed.st");
		const keptFile = join(directory, "kept.st");
		writeFileSync(keptFile, "FUNCTION_BLOCK Kept END_FUNCTION_BLOCK");
		const removed = pou(removedFile, "Removed");
		const kept = pou(keptFile, "Kept");
		const data = type(removedFile, "Data");
		manager.bulkInsertFileData(removedFile, "content", [removed], [{
			id: "global-list", name: "Globals", direction: "VAR_GLOBAL", file_path: removedFile,
		}], [variable(removed)], [data], [], [{
			id: "field", parent_type_id: data.id, name: "value", field_type: "INT", file_path: removedFile,
		}], [reference(removed, "Kept")]);
		save(manager, keptFile, [kept], [], [reference(kept, "Removed")]);
		manager.replaceDiagnostics(removedFile, [{ id: "diag", file_path: removedFile, line: 1, message: "error" }]);
		const result = manager.cleanStaleEntries();
		expect(result.removedFiles).toEqual([removedFile]);
		expect(manager.getAllPOUs().map((row) => row.id)).toEqual([kept.id]);
		expect(manager.getDiagnosticsByFile(removedFile)).toEqual([]);
		for (const table of ["st_fields", "st_variable_lists", "st_relationships"]) {
			expect(manager.getDb().query(`SELECT COUNT(*) AS count FROM ${table}`).get().count).toBe(0);
		}
		expect(manager.getDb().query("SELECT from_id FROM st_symbolic_references").all()).toEqual([{ from_id: kept.id }]);
	});

	test("replaces diagnostics atomically, including a clean empty result", () => {
		const manager = open();
		manager.replaceDiagnostics("file.st", [{ id: "d", file_path: "file.st", line: 1, message: "before" }]);
		expect(() => manager.replaceDiagnostics("file.st", [{ id: "bad", file_path: "other.st", line: 1, message: "after" }])).toThrow();
		expect(manager.getDiagnosticsByFile("file.st")[0]?.message).toBe("before");
		manager.replaceDiagnostics("file.st", []);
		expect(manager.getDiagnosticsByFile("file.st")).toEqual([]);
	});

	test("migrates v4 file records once and tracks index format and explicit invalidation", () => {
		const path = join(tempDirectory(), "v4.db");
		const legacy = new Database(path);
		legacy.exec(`CREATE TABLE st_files (
			path TEXT PRIMARY KEY, hash TEXT NOT NULL, last_indexed INTEGER NOT NULL,
			pou_count INTEGER NOT NULL DEFAULT 0, var_count INTEGER NOT NULL DEFAULT 0
		); INSERT INTO st_files VALUES ('old.st', 'old', 1, 0, 0);
		CREATE TABLE st_bus_cache (id TEXT); CREATE TABLE st_agent_metrics (id TEXT);`);
		legacy.close();
		let manager = open(path);
		expect(manager.getFileByPath("old.st")?.index_version).toBe(0);
		const owner = pou("old.st", "Owner");
		save(manager, owner.file_path, [owner]);
		expect(manager.getFileByPath("old.st")?.index_version).toBe(INDEX_FORMAT_VERSION);
		manager.close();
		manager = open(path);
		expect(manager.getFileByPath("old.st")?.index_version).toBe(INDEX_FORMAT_VERSION);
		manager.markFileDirty("old.st");
		expect(manager.getFileByPath("old.st")?.index_version).toBe(0);
		expect(manager.getDb().query("SELECT name FROM sqlite_master WHERE name IN ('st_bus_cache', 'st_agent_metrics')").all()).toEqual([]);
	});

	test("invalidates only callers pinned to a deleted target file", () => {
		const manager = open();
		const target = pou("old-target.st", "Target");
		const pinned = pou("pinned.st", "Pinned");
		const symbolic = pou("symbolic.st", "Symbolic");
		const unrelated = pou("unrelated.st", "Unrelated");
		save(manager, target.file_path, [target]);
		save(manager, pinned.file_path, [pinned], [], [reference(pinned, "Target", "pou", "./old-target.st")]);
		save(manager, symbolic.file_path, [symbolic], [], [reference(symbolic, "Target")]);
		save(manager, unrelated.file_path, [unrelated], [], [reference(unrelated, "Elsewhere", "pou", "other.st")]);
		manager.deleteFileData(target.file_path);
		expect(manager.getFileByPath(pinned.file_path)?.index_version).toBe(0);
		expect(manager.getFileByPath(symbolic.file_path)?.index_version).toBe(INDEX_FORMAT_VERSION);
		expect(manager.getFileByPath(unrelated.file_path)?.index_version).toBe(INDEX_FORMAT_VERSION);
		const moved = pou("new-target.st", "Target");
		save(manager, moved.file_path, [moved]);
		expect(manager.getOutgoingCalls(pinned.id)).toEqual([]);
		expect(manager.getOutgoingCalls(symbolic.id)[0]?.to_id).toBe(moved.id);
		save(manager, pinned.file_path, [pinned], [], [reference(pinned, "Target", "pou", moved.file_path)]);
		expect(manager.getOutgoingCalls(pinned.id)[0]?.to_id).toBe(moved.id);
		expect(manager.getFileByPath(pinned.file_path)?.index_version).toBe(INDEX_FORMAT_VERSION);
	});

	test("invalidates already unresolved pinned references when their file disappears", () => {
		const manager = open();
		const target = pou("old-target.st", "Target");
		const caller = pou("caller.st", "Caller");
		save(manager, target.file_path, [target]);
		save(manager, caller.file_path, [caller], [], [reference(caller, "Target", "pou", "./old-target.st")]);
		save(manager, target.file_path, [pou(target.file_path, "Renamed")]);
		expect(manager.getOutgoingCalls(caller.id)).toEqual([]);
		expect(manager.getFileByPath(caller.file_path)?.index_version).toBe(INDEX_FORMAT_VERSION);
		manager.deleteFileData(target.file_path);
		expect(manager.getFileByPath(caller.file_path)?.index_version).toBe(0);
	});

	test("normalizes pinned paths with platform-specific case and separator rules", () => {
		expect(referenceFileKey("D:/Project/src/../Main.st", "win32"))
			.toBe(referenceFileKey("d:\\project\\Main.st", "win32"));
		expect(referenceFileKey("/project/src/../Main.st", "linux"))
			.toBe(referenceFileKey("/project/Main.st", "linux"));
		expect(referenceFileKey("/project/Main.st", "linux"))
			.not.toBe(referenceFileKey("/project/main.st", "linux"));
	});

	test("rejects foreign reference sources and cross-table edge ID collisions", () => {
		const manager = open();
		const first = pou("first.st", "First");
		const second = pou("second.st", "Second");
		save(manager, first.file_path, [first], [], [reference(first, "Missing")], [{
			id: "foreign-direct", from_id: first.id, to_id: first.id, type: "CALLS", file_path: first.file_path,
		}]);
		const before = snapshot(manager, true);
		expect(() => save(manager, second.file_path, [second], [], [{
			...reference(second, "Missing"), from_id: first.id,
		}])).toThrow("source belongs to another file");
		expect(() => save(manager, second.file_path, [second], [], [{
			...reference(second, "Missing"), id: "foreign-direct",
		}])).toThrow("ID belongs to another file");
		expect(() => save(manager, second.file_path, [second], [], [], [{
			id: reference(first, "Missing").id, from_id: second.id, to_id: second.id,
			type: "CALLS", file_path: second.file_path,
		}])).toThrow("belongs to another symbolic reference");
		expect(snapshot(manager, true)).toEqual(before);
	});

	test("reset clears every graph-owned table and keeps metadata", () => {
		const manager = open();
		const owner = pou("owner.st", "Owner");
		const data = type("owner.st", "Data");
		manager.bulkInsertFileData(owner.file_path, "content", [owner], [{
			id: "global-list", name: "Globals", direction: "VAR_GLOBAL", file_path: owner.file_path,
		}], [variable(owner)], [data], [], [{
			id: "field", parent_type_id: data.id, name: "value", field_type: "INT", file_path: owner.file_path,
		}], [reference(owner, "Missing")]);
		manager.replaceDiagnostics(owner.file_path, [{ id: "diag", file_path: owner.file_path, line: 1, message: "error" }]);
		manager.setMeta("lspPath", "trust-lsp");
		manager.resetGraph();
		for (const rows of Object.values(snapshot(manager))) expect(rows).toEqual([]);
		expect(manager.getMeta("lspPath")).toBe("trust-lsp");
	});
});
