import { afterEach, expect, test } from "bun:test";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { pathToFileURL } from "node:url";
import { buildEdges } from "../src/graph/index.js";
import type { LSPCallHierarchyItem, LSPClient } from "../src/lsp/index.js";
import { extractCallCandidates } from "../src/st/call-extractor.js";
import { extractComments, maskNonCode, stripComments } from "../src/st/comment-stripper.js";
import type { Entity, STPOU, STSQLiteManager, STSymbolicReference } from "../src/st/index.js";
import { STSQLiteManager as Manager } from "../src/st/index.js";
import { collectCallReferences, extractStage, persistStage, resolveStage } from "../src/st/pipeline/index.js";
import { namedType } from "../src/st/type-reference.js";

const managers: STSQLiteManager[] = [];
afterEach(() => { for (const manager of managers.splice(0)) manager.close(); });
function manager() {
 const result = new Manager(":memory:");
 result.initialize();
 managers.push(result);
 return result;
}
const noCalls = {
 prepareCallHierarchy: async () => [],
 getCallHierarchyOutgoingCalls: async () => [],
};
function entity(file: string, name: string, type: Entity["type"], line: number): Entity {
 return { id: `${file}:${name}`, name, type, file, line, column: 1, metadata: { kind: 12 } };
}
function facts(source: string, file: string, definitions: Array<[string, Entity["type"]]>) {
 const lines = maskNonCode(source).split("\n");
 const entities = definitions.map(([name, type]) => {
  const index = lines.findIndex((line) => new RegExp(`^\\s*(?:FUNCTION_BLOCK|FUNCTION|PROGRAM|TYPE)\\s+${name}\\b`, "i").test(line));
  expect(index).toBeGreaterThanOrEqual(0);
  return entity(file, name, type, index + 1);
 });
 const extracted = extractStage(source);
 return resolveStage(entities, buildEdges(entities), extracted.varsByScope, extracted.extendsImplements, extracted.pouEndLines, file);
}
async function project(db: STSQLiteManager, file: string, source: string, definitions: Array<[string, Entity["type"]]>) {
 const resolved = facts(source, file, definitions);
 resolved.references.push(...await collectCallReferences(noCalls, pathToFileURL(file).href, source, resolved.pous, resolved.variables, file));
 const result = persistStage({ ...resolved, filePath: file, hash: source, diagnostics: [] }, db);
 return { ...resolved, result };
}
function edges(db: STSQLiteManager) {
 return db.getDb().query("SELECT type, from_id, to_id, file_path, line, metadata FROM st_relationships ORDER BY type, from_id, to_id, line").all();
}
function emptyFunction(name: string) { return `FUNCTION ${name} : INT\n${name} := 1;\nEND_FUNCTION\n`; }

test("comment and literal masking preserves exact offsets and ignores documentation-looking strings", () => {
 const source = `(* multiline\n (* nested *) block *)\r\nPROGRAM Real\nVAR\n text : STRING := 'http://host/$'quoted(*x*)';\nEND_VAR\ntext := 'FakeCall()'; // CommentCall()\n{other FakePragma()}\nRealCall();\nEND_PROGRAM\n`;
 const stripped = stripComments(source);
 const masked = maskNonCode(source);
 expect(stripped.length).toBe(source.length);
 expect(masked.length).toBe(source.length);
 expect([...source.matchAll(/\n/g)].map((m) => m.index)).toEqual([...masked.matchAll(/\n/g)].map((m) => m.index));
 expect(stripped.indexOf("PROGRAM Real")).toBe(source.indexOf("PROGRAM Real"));
 expect(stripped).toContain("'http://host/$'quoted(*x*)'");
 expect(extractComments(source)).toHaveLength(2);
 expect(extractCallCandidates(source).map((call) => call.calleeName)).toEqual(["RealCall"]);
});

test("source facts ignore commented declarations and string literals; local TYPE proximity creates no dependency", () => {
 const source = [
  "TYPE Used : STRUCT", "value : INT;", "END_STRUCT END_TYPE",
  "TYPE Unused : STRUCT", "value : INT;", "END_STRUCT END_TYPE",
  "FUNCTION_BLOCK Real", "VAR", "actual : Used;",
  "(*", "fake : Unused;", "FUNCTION_BLOCK Fake", "*)", "END_VAR",
  "text := 'FUNCTION_BLOCK Real EXTENDS Unused';",
  "END_FUNCTION_BLOCK", "",
 ].join("\n");
 const resolved = facts(source, "/source.st", [["Used", "TYPE"], ["Unused", "TYPE"], ["Real", "FUNCTION_BLOCK"]]);
 expect(resolved.variables.map((v) => [v.name, v.var_type])).toEqual([["actual", "Used"]]);
 expect(resolved.pous[0].end_line).toBe(16);
 expect(resolved.references.map((r) => [r.type, r.target_name])).toEqual([["USES_TYPE", "Used"]]);
 expect(resolved.relationships).toEqual([]);
});

test("same-file, forward, instance and type references materialize after one pass in either file order", async () => {
 const a = "/A_Main.st", z = "/Z_Later.st";
 const source = [
  "PROGRAM Main", "VAR", "worker : FB_Worker;", "END_VAR",
  "Inner();", "Later();", "worker();", "END_PROGRAM",
  "FUNCTION Inner : INT", "Inner := 1;", "END_FUNCTION", "",
 ].join("\n");
 const target = emptyFunction("Later") + "FUNCTION_BLOCK FB_Worker\nEND_FUNCTION_BLOCK\n";
 const first = manager();
 const initial = await project(first, a, source, [["Main", "PROGRAM"], ["Inner", "FUNCTION"]]);
 expect(initial.references.filter((r) => r.type === "CALLS")).toHaveLength(3);
 expect(first.countRelationshipsByFile(a)).toBe(1);
 await project(first, z, target, [["Later", "FUNCTION"], ["FB_Worker", "FUNCTION_BLOCK"]]);
 expect(first.countRelationshipsByFile(a)).toBe(4);
 const reverse = manager();
 await project(reverse, z, target, [["Later", "FUNCTION"], ["FB_Worker", "FUNCTION_BLOCK"]]);
 await project(reverse, a, source, [["Main", "PROGRAM"], ["Inner", "FUNCTION"]]);
 expect(edges(first)).toEqual(edges(reverse));
});

test("LSP locations take priority per call token while unrelated unresolved candidates survive", async () => {
 const callerPath = join(tmpdir(), "st-calls-fixture", "caller.st");
 const methodPath = join(tmpdir(), "st-calls-fixture", "method.st");
 const source = "PROGRAM Main\ninstance.Run(); Missing();\nEND_PROGRAM\n";
 const resolved = facts(source, "/caller.st", [["Main", "PROGRAM"]]);
 const item: LSPCallHierarchyItem = {
  name: "Main", kind: 12, uri: pathToFileURL(callerPath).href,
  range: { start: { line: 0, character: 0 }, end: { line: 2, character: 11 } },
  selectionRange: { start: { line: 0, character: 8 }, end: { line: 0, character: 12 } },
 };
 const client: Pick<LSPClient, "prepareCallHierarchy" | "getCallHierarchyOutgoingCalls"> = {
  prepareCallHierarchy: async () => [item],
  getCallHierarchyOutgoingCalls: async () => [{
   to: { ...item, name: "ActualMethod", uri: pathToFileURL(methodPath).href },
   fromRanges: [{ start: { line: 1, character: 9 }, end: { line: 1, character: 12 } }],
  }],
 };
 const references = await collectCallReferences(client, item.uri, source, resolved.pous, [], "/caller.st");
 expect(references.map((r) => r.target_name)).toEqual(["ActualMethod", "Missing"]);
 expect(references[0].target_file?.replace(/\\/g, "/")).toEndWith("/method.st");
 expect(references[0].metadata).toContain("lsp_callHierarchy");
});

test("unchanged caller facts follow target rename/delete/reappearance and match a fresh final projection", async () => {
 const db = manager(), fresh = manager();
 const caller = "PROGRAM Main\nTarget();\nEND_PROGRAM\n";
 await project(db, "/caller.st", caller, [["Main", "PROGRAM"]]);
 await project(db, "/target.st", emptyFunction("Target"), [["Target", "FUNCTION"]]);
 expect(db.countRelationshipsByFile("/caller.st")).toBe(1);
 const callerRecord = db.getFileByPath("/caller.st");
 await project(db, "/target.st", emptyFunction("Renamed"), [["Renamed", "FUNCTION"]]);
 expect(db.countRelationshipsByFile("/caller.st")).toBe(0);
 expect(db.getFileByPath("/caller.st")).toEqual(callerRecord);
 await project(db, "/target.st", emptyFunction("Target"), [["Target", "FUNCTION"]]);
 expect(db.countRelationshipsByFile("/caller.st")).toBe(1);
 db.deleteFileData("/target.st");
 expect(db.countRelationshipsByFile("/caller.st")).toBe(0);
 await project(db, "/target.st", emptyFunction("Target"), [["Target", "FUNCTION"]]);
 await project(fresh, "/target.st", emptyFunction("Target"), [["Target", "FUNCTION"]]);
 await project(fresh, "/caller.st", caller, [["Main", "PROGRAM"]]);
 expect(edges(db)).toEqual(edges(fresh));
});

test("graph, file hash, symbolic references and diagnostics roll back as one publication", async () => {
 const db = manager();
 const initial = await project(db, "/target.st", emptyFunction("Before"), [["Before", "FUNCTION"]]);
 db.replaceDiagnostics("/target.st", [{ id: "original", file_path: "/target.st", line: 1, message: "old diagnostic" }]);
 const before = db.getFileByPath("/target.st");
 const snapshot = facts(emptyFunction("After"), "/target.st", [["After", "FUNCTION"]]);
 db.getDb().exec("CREATE TRIGGER reject_diagnostic BEFORE INSERT ON st_diagnostics WHEN NEW.message = 'reject' BEGIN SELECT RAISE(ABORT, 'diagnostic failure'); END");
 expect(() => persistStage({
  ...snapshot, filePath: "/target.st", hash: "changed",
  diagnostics: [{ id: "next", file_path: "/target.st", line: 1, message: "reject" }],
 }, db)).toThrow("diagnostic failure");
 expect(db.getFileByPath("/target.st")).toEqual(before);
 expect(db.getAllPOUs().map((p) => p.name)).toEqual(initial.pous.map((p) => p.name));
 expect(db.getDiagnosticsByFile("/target.st")[0].message).toBe("old diagnostic");
 const invalid: STSymbolicReference = { id: "bad", from_id: "missing", target_name: "After", target_kind: "pou", type: "CALLS", file_path: "/target.st" };
 expect(() => persistStage({ ...snapshot, filePath: "/target.st", hash: "bad", references: [invalid], diagnostics: [] }, db)).toThrow("Invalid file snapshot");
 expect(db.getFileByPath("/target.st")).toEqual(before);
 expect(db.getDiagnosticsByFile("/target.st")).toHaveLength(1);
});

test("type extraction distinguishes user types from builtins and strips nested wrappers", () => {
 expect(namedType("ARRAY[0..4] OF POINTER TO Motor := 0")).toBe("Motor");
 expect(namedType("POINTER TO ARRAY[0..4] OF ARRAY[0..2] OF Motor")).toBe("Motor");
 expect(namedType("INT := 2")).toBeUndefined();
 expect(namedType("STRING(80)")).toBeUndefined();
 expect(namedType("Namespace.Motor")).toBe("Namespace.Motor");
});
