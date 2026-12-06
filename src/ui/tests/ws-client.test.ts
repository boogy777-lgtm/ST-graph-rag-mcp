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
