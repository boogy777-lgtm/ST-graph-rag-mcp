import {
	applyEdgeChanges,
	applyNodeChanges,
	type Edge,
	type EdgeChange,
	type Node,
	type NodeChange,
} from "@xyflow/react";
import { create } from "zustand";

export type PouNode = Node<{ label: string; type: string }, "pou">;
export type PouEdge = Edge<{ relation: string }>;
type GraphStatus =
	| "idle"
	| "loading"
	| "ready"
	| "empty"
	| "no-workspace"
	| "error";

interface GraphState {
	nodes: PouNode[];
	edges: PouEdge[];
	status: GraphStatus;
	error: string | null;
	refreshing: boolean;
	lastUpdated: number | null;
	selectedId: string | null;
	omittedEdges: number;
	fetchGraph: (snapshotVersion?: number) => Promise<void>;
	cancelFetch: () => void;
	selectNode: (id: string | null) => void;
	resetLayout: () => void;
	onNodesChange: (changes: NodeChange<PouNode>[]) => void;
	onEdgesChange: (changes: EdgeChange<PouEdge>[]) => void;
}

export const useGraphStore = create<GraphState>((set, get) => {
	let controller: AbortController | null = null;
	let requestId = 0;
	let snapshotGeneration: number | undefined;
	return {
		nodes: [],
		edges: [],
		status: "idle",
		error: null,
		refreshing: false,
		lastUpdated: null,
		selectedId: null,
		omittedEdges: 0,
		selectNode: (id) => {
			const selectedId = get().nodes.some((node) => node.id === id) ? id : null;
			set({
				selectedId,
				nodes: get().nodes.map((node) => ({
					...node,
					selected: node.id === selectedId,
				})),
			});
		},
		resetLayout: () => set({ nodes: layoutNodes(get().nodes, get().edges) }),
		onNodesChange: (changes) => {
			const nodes = applyNodeChanges(changes, get().nodes);
			set({
				nodes,
				selectedId: nodes.find((node) => node.selected)?.id ?? null,
			});
		},
		onEdgesChange: (changes) =>
			set({ edges: applyEdgeChanges(changes, get().edges) }),
		cancelFetch: () => {
			requestId++;
			controller?.abort();
			controller = null;
			set({ refreshing: false });
		},
		fetchGraph: async (snapshotVersion) => {
			if (
				snapshotVersion !== undefined &&
				snapshotVersion !== snapshotGeneration
			) {
				snapshotGeneration = snapshotVersion;
				requestId++;
				controller?.abort();
				controller = null;
			}
			if (controller !== null) return;
			const currentRequest = ++requestId;
			const request = new AbortController();
			controller = request;
			let timedOut = false;
			const timeout = setTimeout(() => {
				timedOut = true;
				request.abort();
			}, 15_000);
			set({
				refreshing: true,
				status: get().status === "idle" ? "loading" : get().status,
			});
			try {
				const response = await fetch("/api/graph/snapshot", {
					signal: request.signal,
					cache: "no-store",
				});
				const payload: unknown = await response.json();
				if (currentRequest !== requestId) return;
				const message =
					isRecord(payload) && typeof payload.error === "string"
						? payload.error
						: null;
				if (response.status === 400 && message === "No active workspace") {
					set({
						nodes: [],
						edges: [],
						selectedId: null,
						status: "no-workspace",
						error: null,
						lastUpdated: null,
						omittedEdges: 0,
					});
					return;
				}
				if (!response.ok || message)
					throw new Error(
						message ?? `Graph request failed (${response.status}).`,
					);
				const snapshot = parseSnapshot(payload);
				const previous = new Map(get().nodes.map((node) => [node.id, node]));
				const selectedId = snapshot.nodes.some(
					(node) => node.id === get().selectedId,
				)
					? get().selectedId
					: null;
				const nodes = layoutNodes(snapshot.nodes, snapshot.edges).map(
					(node) => ({
						...node,
						position: previous.get(node.id)?.position ?? node.position,
						selected: node.id === selectedId,
					}),
				);
				set({
					...snapshot,
					nodes,
					selectedId,
					status: nodes.length > 0 ? "ready" : "empty",
					error: null,
					lastUpdated: Date.now(),
				});
			} catch (error) {
				if (currentRequest !== requestId) return;
				set({
					status: "error",
					error: timedOut
						? "The graph request timed out. Check that the MCP server is running, then retry."
						: error instanceof Error
							? error.message
							: "Unable to load the graph. Check the MCP server and retry.",
				});
			} finally {
				clearTimeout(timeout);
				if (currentRequest === requestId) {
					controller = null;
					set({ refreshing: false });
				}
			}
		},
	};
});

function isRecord(value: unknown): value is Record<string, unknown> {
	return typeof value === "object" && value !== null;
}

function identifier(value: unknown): string | null {
	return (typeof value === "string" && value.length > 0) ||
		(typeof value === "number" && Number.isFinite(value))
		? String(value)
		: null;
}

export function parseSnapshot(payload: unknown): {
	nodes: PouNode[];
	edges: PouEdge[];
	omittedEdges: number;
} {
	if (
		!isRecord(payload) ||
		!Array.isArray(payload.nodes) ||
		!Array.isArray(payload.edges)
	)
		throw new Error(
			"The server returned an invalid graph snapshot. Retry after restarting the MCP server.",
		);
	const nodes = new Map<string, PouNode>();
	for (const raw of payload.nodes) {
		if (!isRecord(raw) || !isRecord(raw.data))
			throw new Error("The graph contains an unreadable entity.");
		const id = identifier(raw.id);
		if (id === null || typeof raw.data.label !== "string")
			throw new Error(
				"The graph contains an entity without a valid identifier or name.",
			);
		nodes.set(id, {
			id,
			type: "pou",
			ariaLabel: `${raw.data.label || id} (${typeof raw.data.type === "string" ? raw.data.type : "POU"})`,
			position: { x: 0, y: 0 },
			data: {
				label: raw.data.label || id,
				type: typeof raw.data.type === "string" ? raw.data.type : "UNKNOWN",
			},
		});
	}
	const edges = new Map<string, PouEdge>();
	let omittedEdges = 0;
	for (const raw of payload.edges) {
		if (!isRecord(raw))
			throw new Error("The graph contains an unreadable relationship.");
		const source = identifier(raw.source);
		const target = identifier(raw.target);
		if (source === null || target === null)
			throw new Error(
				"The graph contains a relationship without valid endpoints.",
			);
		if (!nodes.has(source) || !nodes.has(target)) {
			omittedEdges++;
			continue;
		}
		const relation = typeof raw.label === "string" ? raw.label : "RELATED";
		const id = identifier(raw.id) ?? JSON.stringify([source, target, relation]);
		edges.set(id, {
			id,
			source,
			target,
			label: relation,
			data: { relation },
			type: "smoothstep",
			style: { stroke: "var(--color-fg-dim)", strokeWidth: 1.25 },
			labelStyle: { fill: "var(--color-fg-muted)", fontSize: 11 },
			labelBgStyle: { fill: "var(--color-panel)" },
		});
	}
	return {
		nodes: [...nodes.values()],
		edges: [...edges.values()],
		omittedEdges,
	};
}

export function layoutNodes(nodes: PouNode[], edges: PouEdge[]): PouNode[] {
	const sorted = [...nodes].sort(
		(a, b) =>
			a.data.label.localeCompare(b.data.label) || a.id.localeCompare(b.id),
	);
	const children = new Map(sorted.map((node) => [node.id, [] as string[]]));
	const incoming = new Set<string>();
	for (const edge of edges) {
		children.get(edge.source)?.push(edge.target);
		incoming.add(edge.target);
	}
	const depths = new Map<string, number>();
	const roots = sorted.filter((node) => !incoming.has(node.id));
	for (const root of [...roots, ...sorted]) {
		if (depths.has(root.id)) continue;
		depths.set(root.id, 0);
		const queue = [root.id];
		for (let index = 0; index < queue.length; index++) {
			const id = queue[index];
			for (const child of children.get(id) ?? []) {
				if (depths.has(child)) continue;
				depths.set(child, (depths.get(id) ?? 0) + 1);
				queue.push(child);
			}
		}
	}
	const rows = new Map<number, number>();
	return sorted.map((node) => {
		const column = depths.get(node.id) ?? 0;
		const row = rows.get(column) ?? 0;
		rows.set(column, row + 1);
		return { ...node, position: { x: column * 310, y: row * 120 } };
	});
}
