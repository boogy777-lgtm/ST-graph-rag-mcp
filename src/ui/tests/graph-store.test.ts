import { afterEach, beforeEach, expect, test } from "bun:test";
import {
	layoutNodes,
	parseSnapshot,
	useGraphStore,
} from "../src/stores/graphStore.js";

const originalFetch = globalThis.fetch;

function snapshot(label = "PLC_Main") {
	return {
		nodes: [
			{ id: "main", data: { label, type: "PROGRAM" } },
			{ id: "motor", data: { label: "FB_Motor", type: "FUNCTION_BLOCK" } },
		],
		edges: [
			{
				id: "main-motor-CALLS",
				source: "main",
				target: "motor",
				label: "CALLS",
			},
		],
	};
}

function jsonResponse(payload: unknown, status = 200): Response {
	return new Response(JSON.stringify(payload), {
		status,
		headers: { "content-type": "application/json" },
	});
}

function mockFetch(
	implementation: (
		input: RequestInfo | URL,
		init?: RequestInit,
	) => Promise<Response>,
) {
	globalThis.fetch = implementation as typeof fetch;
}

beforeEach(() => {
	useGraphStore.getState().cancelFetch();
	useGraphStore.setState({
		nodes: [],
		edges: [],
		status: "idle",
		error: null,
		refreshing: false,
		lastUpdated: null,
		selectedId: null,
		omittedEdges: 0,
	});
});

afterEach(() => {
	useGraphStore.getState().cancelFetch();
	globalThis.fetch = originalFetch;
});

test("graph snapshots retain stable IDs and report links outside the POU view", () => {
	const data = snapshot();
	data.edges.push({
		id: "external-type",
		source: "main",
		target: "type-only",
		label: "USES_TYPE",
	});
	const parsed = parseSnapshot(data);
	expect(parsed.nodes.map((node) => node.id)).toEqual(["main", "motor"]);
	expect(parsed.nodes.every((node) => node.type === "pou")).toBe(true);
	expect(parsed.edges.map((edge) => edge.id)).toEqual(["main-motor-CALLS"]);
	expect(parsed.omittedEdges).toBe(1);
	expect(() => parseSnapshot({ error: "No DB" })).toThrow(
		"invalid graph snapshot",
	);
});

test("layout handles cycles and disconnected entities without overlapping nodes", () => {
	const data = snapshot();
	data.nodes.push({
		id: "unused",
		data: { label: "Unused", type: "FUNCTION" },
	});
	data.edges.push({
		id: "return",
		source: "motor",
		target: "main",
		label: "CALLS",
	});
	const parsed = parseSnapshot(data);
	const positioned = layoutNodes(parsed.nodes, parsed.edges);
	expect(positioned).toEqual(layoutNodes(parsed.nodes, parsed.edges));
	expect(
		new Set(positioned.map((node) => `${node.position.x}:${node.position.y}`))
			.size,
	).toBe(3);
	expect(
		positioned.every(
			(node) =>
				Number.isFinite(node.position.x) && Number.isFinite(node.position.y),
		),
	).toBe(true);
});

test("refresh preserves a user's node position and selection while updating data", async () => {
	mockFetch(async () => jsonResponse(snapshot()));
	await useGraphStore.getState().fetchGraph();
	useGraphStore.getState().selectNode("main");
	useGraphStore
		.getState()
		.onNodesChange([
			{ id: "main", type: "position", position: { x: 473, y: 291 } },
		]);
	mockFetch(async () => jsonResponse(snapshot("PLC_Main_updated")));
	await useGraphStore.getState().fetchGraph();
	const node = useGraphStore
		.getState()
		.nodes.find((item) => item.id === "main");
	expect(node?.position).toEqual({ x: 473, y: 291 });
	expect(node?.selected).toBe(true);
	expect(node?.data.label).toBe("PLC_Main_updated");
	expect(useGraphStore.getState().selectedId).toBe("main");
});

test("HTTP errors keep the last snapshot visible and a successful retry clears stale state", async () => {
	mockFetch(async () => jsonResponse(snapshot()));
	await useGraphStore.getState().fetchGraph();
	const previousUpdate = useGraphStore.getState().lastUpdated;
	mockFetch(async () =>
		jsonResponse({ error: "Temporarily unavailable" }, 503),
	);
	await useGraphStore.getState().fetchGraph();
	expect(useGraphStore.getState().status).toBe("error");
	expect(useGraphStore.getState().error).toBe("Temporarily unavailable");
	expect(useGraphStore.getState().nodes).toHaveLength(2);
	expect(useGraphStore.getState().lastUpdated).toBe(previousUpdate);
	expect(useGraphStore.getState().refreshing).toBe(false);
	mockFetch(async () => jsonResponse(snapshot()));
	await useGraphStore.getState().fetchGraph();
	expect(useGraphStore.getState().status).toBe("ready");
	expect(useGraphStore.getState().error).toBeNull();
});

test("no active workspace clears previous entities and differs from an empty index", async () => {
	mockFetch(async () => jsonResponse(snapshot()));
	await useGraphStore.getState().fetchGraph();
	useGraphStore.getState().selectNode("main");
	mockFetch(async () => jsonResponse({ error: "No active workspace" }, 400));
	await useGraphStore.getState().fetchGraph();
	expect(useGraphStore.getState().status).toBe("no-workspace");
	expect(useGraphStore.getState().nodes).toHaveLength(0);
	expect(useGraphStore.getState().selectedId).toBeNull();
	mockFetch(async () => jsonResponse({ nodes: [], edges: [] }));
	await useGraphStore.getState().fetchGraph();
	expect(useGraphStore.getState().status).toBe("empty");
	expect(useGraphStore.getState().refreshing).toBe(false);
});

test("same-generation and manual overlapping refreshes make one request", async () => {
	let requests = 0;
	let finish: (value: Response) => void = () => {};
	mockFetch(() => {
		requests++;
		return new Promise((resolve) => {
			finish = resolve;
		});
	});
	const first = useGraphStore.getState().fetchGraph(7);
	await useGraphStore.getState().fetchGraph(7);
	await useGraphStore.getState().fetchGraph();
	expect(requests).toBe(1);
	expect(useGraphStore.getState().refreshing).toBe(true);
	finish(jsonResponse(snapshot()));
	await first;
	expect(useGraphStore.getState().refreshing).toBe(false);
});

test("a new telemetry generation supersedes a pending refresh and rejects its late snapshot", async () => {
	let oldSignal: AbortSignal | undefined;
	let finishOld: (value: Response) => void = () => {};
	mockFetch((_input, init) => {
		oldSignal = init?.signal ?? undefined;
		return new Promise((resolve) => {
			finishOld = resolve;
		});
	});
	const oldRequest = useGraphStore.getState().fetchGraph(11);
	mockFetch(async () => jsonResponse(snapshot("Authoritative snapshot")));
	await useGraphStore.getState().fetchGraph(12);
	expect(oldSignal?.aborted).toBe(true);
	expect(
		useGraphStore.getState().nodes.find((node) => node.id === "main")?.data
			.label,
	).toBe("Authoritative snapshot");
	finishOld(jsonResponse(snapshot("Obsolete snapshot")));
	await oldRequest;
	expect(
		useGraphStore.getState().nodes.find((node) => node.id === "main")?.data
			.label,
	).toBe("Authoritative snapshot");
	expect(useGraphStore.getState().status).toBe("ready");
	expect(useGraphStore.getState().error).toBeNull();
	expect(useGraphStore.getState().refreshing).toBe(false);
});

test("unmount aborts a pending request and its late response cannot replace newer data", async () => {
	let signal: AbortSignal | undefined;
	let finishOld: (value: Response) => void = () => {};
	mockFetch((_input, init) => {
		signal = init?.signal ?? undefined;
		return new Promise((resolve) => {
			finishOld = resolve;
		});
	});
	const oldRequest = useGraphStore.getState().fetchGraph();
	useGraphStore.getState().cancelFetch();
	expect(signal?.aborted).toBe(true);
	expect(useGraphStore.getState().refreshing).toBe(false);
	mockFetch(async () => jsonResponse(snapshot("New workspace snapshot")));
	await useGraphStore.getState().fetchGraph();
	finishOld(jsonResponse(snapshot("Stale workspace snapshot")));
	await oldRequest;
	expect(
		useGraphStore.getState().nodes.find((node) => node.id === "main")?.data
			.label,
	).toBe("New workspace snapshot");
	expect(useGraphStore.getState().status).toBe("ready");
	expect(useGraphStore.getState().refreshing).toBe(false);
});
