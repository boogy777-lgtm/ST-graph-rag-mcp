import { describe, expect, test } from "bun:test";
import {
	deriveToolCalls,
	isTelemetryEvent,
	parseServerMessage,
	type TelemetryEvent,
} from "../src/types.js";

const started: TelemetryEvent = {
	id: 1,
	ts: 1000,
	kind: "tool_started",
	callId: "call-a",
	tool: "search",
	argsPreview: "{query: 'motor'}",
};
const completed: TelemetryEvent = {
	id: 2,
	ts: 1250,
	kind: "tool_completed",
	callId: "call-a",
	tool: "search",
	durationMs: 250,
};

describe("activity telemetry", () => {
	test("rejects identifiers that cannot be safely deduplicated and invalid timestamps", () => {
		expect(isTelemetryEvent(started)).toBe(true);
		expect(isTelemetryEvent({ ...started, id: 0, ts: 0 })).toBe(true);
		for (const id of [
			-1,
			0.5,
			Number.NaN,
			Number.POSITIVE_INFINITY,
			Number.MAX_SAFE_INTEGER + 1,
		]) {
			expect(isTelemetryEvent({ ...started, id })).toBe(false);
		}
		for (const ts of [
			Number.NaN,
			Number.POSITIVE_INFINITY,
			8.64e15 + 1,
			-8.64e15 - 1,
		]) {
			expect(isTelemetryEvent({ ...started, ts })).toBe(false);
		}
	});

	test("drops malformed events while preserving usable events from a batch", () => {
		const parsed = parseServerMessage({
			type: "events",
			events: [
				started,
				{ ...started, id: -1 },
				{ ...started, ts: 9e15 },
				completed,
			],
		});
		expect(parsed).toEqual({ type: "events", events: [started, completed] });
	});

	test("a replayed start never downgrades a completed call", () => {
		const rows = deriveToolCalls([completed, started, started]);
		expect(rows).toHaveLength(1);
		expect(rows[0]).toMatchObject({
			status: "completed",
			startedAt: 1000,
			durationMs: 250,
			argsPreview: "{query: 'motor'}",
		});
	});

	test("failed calls preserve the full error when their start is replayed", () => {
		const failed: TelemetryEvent = {
			...completed,
			kind: "tool_failed",
			error: "Connection reset while reading response",
		};
		const [row] = deriveToolCalls([started, failed, started]);
		expect(row).toMatchObject({
			status: "failed",
			error: "Connection reset while reading response",
			durationMs: 250,
		});
	});

	test("missing and invalid durations stay unknown rather than becoming zero", () => {
		for (const durationMs of [undefined, -10, Number.POSITIVE_INFINITY]) {
			const [row] = deriveToolCalls([{ ...completed, durationMs }]);
			expect(row?.durationMs).toBeNull();
			expect(row?.startedAt).toBe(completed.ts);
		}
	});

	test("calls are newest first and a retained terminal event can stand alone", () => {
		const rows = deriveToolCalls([
			completed,
			{ ...started, id: 3, ts: 2000, callId: "call-b" },
		]);
		expect(rows.map((row) => row.callId)).toEqual(["call-b", "call-a"]);
		expect(rows[1]).toMatchObject({
			status: "completed",
			startedAt: 1000,
			durationMs: 250,
		});
		expect(
			deriveToolCalls(
				[completed, { ...started, id: 3, ts: 2000, callId: "call-b" }],
				1,
			),
		).toHaveLength(1);
	});
});
