import { describe, expect, test } from "bun:test";
import {
	countFailedFiles,
	deriveIndexRun,
	isEventAfter,
} from "../src/StatsPanel.js";
import type { TelemetryEvent, TelemetryEventKind } from "../src/types.js";

function event(
	id: number,
	kind: TelemetryEventKind,
	fields: Record<string, unknown> = {},
): TelemetryEvent {
	return { id, ts: id * 1_000, kind, ...fields };
}

describe("index run telemetry", () => {
	test("a failed file does not finish a run that is still processing files", () => {
		const events = [
			event(1, "index_started", { workspace: "C:/project", totalFiles: 3 }),
			event(2, "index_file_failed", { file: "Broken.st", index: 1, total: 3 }),
			event(3, "index_file_started", { file: "Next.st", index: 2, total: 3 }),
		];
		expect(deriveIndexRun(events)?.status).toBe("running");
		expect(countFailedFiles(events)).toBe(1);
	});

	test("terminal completion preserves partial failure and authoritative totals", () => {
		const events = [
			event(1, "index_started", { workspace: "C:/project", totalFiles: 3 }),
			event(2, "index_file_failed", { file: "Broken.st", total: 3 }),
			event(3, "index_file_done", { file: "Good.st", entities: 2, edges: 1 }),
			event(4, "index_done", {
				indexedFiles: 1,
				skippedFiles: 1,
				totalEntities: 7,
				totalEdges: 4,
				totalTimeMs: 2_500,
			}),
		];
		expect(deriveIndexRun(events)).toMatchObject({
			status: "failed",
			indexedFiles: 1,
			skippedFiles: 1,
			totalEntities: 7,
			totalEdges: 4,
			totalTimeMs: 2_500,
		});
		expect(countFailedFiles(events)).toBe(1);
	});

	test("a new run clears prior failures and can complete with all files unchanged", () => {
		const events = [
			event(1, "index_started", { totalFiles: 1, workspace: "C:/first" }),
			event(2, "index_file_failed", { file: "Broken.st", total: 1 }),
			event(3, "index_done", { indexedFiles: 0, skippedFiles: 0 }),
			event(4, "index_started", { totalFiles: 2, workspace: "C:/second" }),
			event(5, "index_done", { indexedFiles: 0, skippedFiles: 2 }),
		];
		expect(deriveIndexRun(events)).toMatchObject({
			status: "completed",
			workspace: "C:/second",
			indexedFiles: 0,
			skippedFiles: 2,
		});
		expect(countFailedFiles(events)).toBe(0);
	});

	test("incremental batch totals may exclude unchanged files", () => {
		const events = [
			event(1, "index_started", { totalFiles: 2 }),
			event(2, "index_done", { indexedFiles: 2, skippedFiles: 18 }),
		];
		expect(deriveIndexRun(events)).toMatchObject({
			status: "completed",
			totalFiles: 2,
			indexedFiles: 2,
			skippedFiles: 18,
		});
		expect(countFailedFiles(events)).toBe(0);
	});

	test("an incremental run with no changed files is complete, not perpetually running", () => {
		const events = [
			event(1, "index_started", { totalFiles: 0 }),
			event(2, "index_done", { indexedFiles: 0, skippedFiles: 12 }),
		];
		expect(deriveIndexRun(events)?.status).toBe("completed");
		expect(countFailedFiles(events)).toBe(0);
	});

	test("a run-level failure does not invent a failure for every unprocessed file", () => {
		const events = [
			event(1, "index_started", { totalFiles: 20 }),
			event(2, "index_failed", { error: "Language server stopped" }),
		];
		expect(deriveIndexRun(events)?.status).toBe("failed");
		expect(countFailedFiles(events)).toBe(0);
	});

	test("reported terminal errors survive an incomplete event replay", () => {
		const events = [
			event(9, "index_done", {
				workspace: "C:/project",
				indexedFiles: 4,
				skippedFiles: 0,
				errors: 2,
				totalTimeMs: 4_000,
			}),
		];
		expect(deriveIndexRun(events)).toMatchObject({
			status: "failed",
			totalFiles: 6,
			indexedFiles: 4,
		});
		expect(countFailedFiles(events)).toBe(2);
	});

	test("legacy terminal completion ends the run", () => {
		const events = [
			event(1, "index_started", { totalFiles: 1 }),
			event(2, "file_indexed", { file: "Main.st" }),
			event(3, "index_completed", { duration: 1_600 }),
		];
		expect(deriveIndexRun(events)).toMatchObject({
			status: "completed",
			indexedFiles: 1,
			totalTimeMs: 1_600,
		});
	});

	test("unrelated telemetry does not manufacture an indexing run", () => {
		expect(deriveIndexRun([])).toBeNull();
		expect(
			deriveIndexRun([event(1, "tool_completed", { tool: "search" })]),
		).toBeNull();
	});

	test("fresh telemetry from a restarted server is newer even when IDs reset", () => {
		const marker = { id: 8_000, ts: 1_000 };
		expect(isEventAfter({ id: 2, ts: 2_000 }, marker)).toBe(true);
		expect(isEventAfter({ id: 8_001, ts: 1_000 }, marker)).toBe(true);
		expect(isEventAfter({ id: 7_999, ts: 1_000 }, marker)).toBe(false);
		expect(isEventAfter({ id: 8_001, ts: 900 }, marker)).toBe(false);
	});
});
