import { afterEach, beforeEach, expect, test } from "bun:test";
import { WsClient } from "../src/ws-client.js";

const NativeWebSocket = globalThis.WebSocket;
class Socket extends EventTarget {
	static readonly OPEN = 1;
	static instances: Socket[] = [];
	readonly OPEN = 1;
	readyState = 0;
	sent: string[] = [];
	constructor(_url: string) {
		super();
		Socket.instances.push(this);
	}
	open() {
		this.readyState = 1;
		this.dispatchEvent(new Event("open"));
	}
	close() {
		this.readyState = 3;
	}
	finish() {
		this.dispatchEvent(
			Object.assign(new Event("close"), { code: 1006, reason: "Interrupted" }),
		);
	}
	send(value: string) {
		this.sent.push(value);
	}
	receive(events: unknown[]) {
		this.dispatchEvent(
			new MessageEvent("message", {
				data: JSON.stringify({ type: "events", events }),
			}),
		);
	}
	message(value: unknown) {
		this.dispatchEvent(
			new MessageEvent("message", { data: JSON.stringify(value) }),
		);
	}
}
let client: WsClient;
beforeEach(() => {
	Socket.instances = [];
	globalThis.WebSocket = Socket as unknown as typeof WebSocket;
	client = new WsClient({ url: "ws://test/ws", maxBackoffMs: 5 });
});
afterEach(() => {
	client.close();
	globalThis.WebSocket = NativeWebSocket;
});
const event = (id: number, ts = id) => ({
	id,
	ts,
	kind: "tool_completed",
	callId: `call-${id}`,
	tool: "search",
	durationMs: 12,
	ok: true,
});

test("connect is idempotent and replay does not duplicate counters", () => {
	client.connect();
	client.connect();
	expect(Socket.instances).toHaveLength(1);
	const socket = Socket.instances[0];
	socket.open();
	socket.receive([event(1), event(2)]);
	socket.receive([event(2), event(3)]);
	expect(client.events.map((item) => item.id)).toEqual([1, 2, 3]);
	expect(client.lastEventId).toBe(3);
});

test("reconnect replaces the snapshot and accepts IDs restarted by a new process", () => {
	client.connect();
	Socket.instances[0].open();
	Socket.instances[0].receive([event(80), event(81)]);
	client.reconnect();
	const next = Socket.instances[1];
	next.open();
	next.receive([event(1, 1000), event(2, 1001)]);
	next.receive([event(2, 1001)]);
	expect(client.events.map((item) => item.id)).toEqual([1, 2]);
	expect(client.events[0].ts).toBe(1000);
	expect(client.lastEventId).toBe(2);
});

test("superseded socket events cannot close or contaminate the current connection", () => {
	client.connect();
	const previous = Socket.instances[0];
	client.close();
	client.connect();
	const current = Socket.instances[1];
	current.open();
	current.receive([event(1)]);
	previous.open();
	previous.receive([event(999)]);
	previous.finish();
	expect(client.state.status).toBe("open");
	expect(client.events.map((item) => item.id)).toEqual([1]);
});

test("a replay is bounded and retains the latest thousand distinct events", () => {
	client.connect();
	const socket = Socket.instances[0];
	socket.open();
	socket.receive(Array.from({ length: 1100 }, (_, index) => event(index + 1)));
	socket.receive([event(1100)]);
	expect(client.events).toHaveLength(1000);
	expect(client.events[0].id).toBe(101);
	expect(client.lastEventId).toBe(1100);
});

test("closing deliberately cancels a queued retry", async () => {
	client.connect();
	Socket.instances[0].finish();
	client.close();
	await Bun.sleep(15);
	expect(Socket.instances).toHaveLength(1);
	expect(client.state.status).toBe("closed");
});

test("v2 replay is scoped to a stream and a reset accepts restarted IDs", () => {
	const firstStream = "a".repeat(32);
	const secondStream = "b".repeat(32);
	client.connect();
	const first = Socket.instances[0];
	first.open();
	first.message({
		type: "events",
		schemaVersion: 2,
		streamId: firstStream,
		events: [event(80), event(81)],
	});
	expect(client.streamId).toBe(firstStream);
	client.reconnect();
	const second = Socket.instances[1];
	second.open();
	expect(JSON.parse(second.sent[0])).toEqual({
		type: "replay",
		sinceId: 81,
		streamId: firstStream,
	});
	const generation = client.snapshotVersion;
	second.message({
		type: "telemetry_reset",
		schemaVersion: 2,
		streamId: secondStream,
		reason: "stream_changed",
	});
	expect(client.lastEventId).toBe(0);
	expect(client.events).toEqual([]);
	expect(client.snapshotVersion).toBeGreaterThan(generation);
	second.message({
		type: "events",
		schemaVersion: 2,
		streamId: secondStream,
		events: [event(1)],
	});
	second.message({
		type: "events",
		schemaVersion: 2,
		streamId: secondStream,
		events: [event(2)],
	});
	expect(client.events.map((item) => item.id)).toEqual([1, 2]);
});

test("telemetry gaps request an authoritative refresh without inventing tool events", () => {
	const streamId = "a".repeat(32);
	client.connect();
	const socket = Socket.instances[0];
	socket.open();
	socket.message({
		type: "events",
		schemaVersion: 2,
		streamId,
		events: [event(1)],
	});
	const generation = client.snapshotVersion;
	socket.message({
		type: "telemetry_gap",
		schemaVersion: 2,
		streamId,
		firstDroppedId: 2,
		lastDroppedId: 5,
		reason: "pending_overflow",
		oldestAvailableId: 1,
		newestAvailableId: 6,
	});
	expect(client.snapshotVersion).toBe(generation + 1);
	expect(client.lastGap?.lastDroppedId).toBe(5);
	expect(client.events.map((item) => item.id)).toEqual([1]);
});

test("same-stream reconnect merges replay chunks with the retained history", () => {
	const streamId = "a".repeat(32);
	client.connect();
	Socket.instances[0].open();
	Socket.instances[0].message({
		type: "events",
		schemaVersion: 2,
		streamId,
		events: [event(1), event(2)],
	});
	client.reconnect();
	const socket = Socket.instances[1];
	socket.open();
	socket.message({
		type: "events",
		schemaVersion: 2,
		streamId,
		events: [event(3)],
	});
	socket.message({
		type: "events",
		schemaVersion: 2,
		streamId,
		events: [event(4)],
	});
	expect(client.events.map((item) => item.id)).toEqual([1, 2, 3, 4]);
});

test("large retained event payloads respect the four MiB UI budget", () => {
	const streamId = "a".repeat(32);
	client.connect();
	const socket = Socket.instances[0];
	socket.open();
	for (let index = 1; index <= 100; index++) {
		socket.message({
			type: "events",
			schemaVersion: 2,
			streamId,
			events: [{ ...event(index), argsPreview: "x".repeat(60_000) }],
		});
	}
	const bytes = client.events.reduce(
		(sum, item) => sum + new TextEncoder().encode(JSON.stringify(item)).length,
		0,
	);
	expect(bytes).toBeLessThanOrEqual(4 * 1024 * 1024);
	expect(client.events.length).toBeLessThan(100);
	expect(client.lastEventId).toBe(100);
});
