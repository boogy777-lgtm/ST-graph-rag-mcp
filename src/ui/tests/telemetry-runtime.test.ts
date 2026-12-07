import { expect, test } from "bun:test";
import { parseServerMessage, runtimeInfo } from "../src/types.js";

test("runtime v2 and genuine legacy Bun events are distinguished without rewriting", () => {
	const legacy = {
		id: 1,
		ts: 1,
		kind: "server_started" as const,
		bunVersion: "1.4.5",
	};
	expect(runtimeInfo(legacy)).toEqual({ kind: "bun", version: "1.4.5" });
	expect(legacy).toEqual({
		id: 1,
		ts: 1,
		kind: "server_started",
		bunVersion: "1.4.5",
	});
	expect(
		runtimeInfo({
			id: 2,
			ts: 2,
			kind: "server_started",
			schemaVersion: 2,
			runtime: {
				kind: "rust",
				version: "rustc 1.100.1",
				build: {
					applicationVersion: "3.0.0",
					target: "x86_64-pc-windows-msvc",
				},
			},
		}),
	).toEqual({
		kind: "rust",
		version: "rustc 1.100.1",
		build: {
			applicationVersion: "3.0.0",
			target: "x86_64-pc-windows-msvc",
			revision: "unknown",
		},
	});
	expect(runtimeInfo({ id: 3, ts: 3, kind: "server_started" })).toBeNull();
});

test("v2 transport rejects malformed stream IDs and invalid gap ranges", () => {
	expect(
		parseServerMessage({
			type: "events",
			schemaVersion: 2,
			streamId: "bad",
			events: [],
		}),
	).toBeNull();
	expect(
		parseServerMessage({
			type: "telemetry_gap",
			schemaVersion: 2,
			streamId: "a".repeat(32),
			firstDroppedId: 3,
			lastDroppedId: 2,
			oldestAvailableId: 1,
			newestAvailableId: 4,
			reason: "pending_overflow",
		}),
	).toBeNull();
	expect(parseServerMessage({ type: "events", events: [] })).toEqual({
		type: "events",
		events: [],
	});
});
