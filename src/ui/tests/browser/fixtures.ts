import type { Page, WebSocketRoute } from "@playwright/test";
export interface TelemetryEvent {
	id: number;
	ts: number;
	kind: string;
	[key: string]: unknown;
}

const workspace = "D:\\PLC\\PackagingLine";
const start = Date.UTC(2026, 11, 6, 12, 30);
export const sampleEvents: TelemetryEvent[] = [
	{
		id: 1,
		ts: start,
		kind: "server_started",
		pid: 1280,
		schemaVersion: 2,
		runtime: {
			kind: "rust",
			version: "rustc 1.100.1",
			build: {
				applicationVersion: "3.0.0-rc.1",
				revision: "test-fixture",
				target: "fixture",
			},
		},
		uiPort: 61131,
	},
	{ id: 2, ts: start + 100, kind: "index_started", workspace, totalFiles: 8 },
	{
		id: 3,
		ts: start + 500,
		kind: "index_file_done",
		file: `${workspace}\\FB_Conveyor.st`,
		index: 1,
		total: 8,
		entities: 3,
		edges: 5,
		durationMs: 400,
	},
	{
		id: 4,
		ts: start + 1550,
		kind: "index_done",
		workspace,
		indexedFiles: 8,
		skippedFiles: 0,
		totalEntities: 12,
		totalEdges: 18,
		totalTimeMs: 1450,
	},
	{
		id: 5,
		ts: start + 1560,
		kind: "sqlite_stats",
		pous: 12,
		variables: 0,
		types: 0,
		relationships: 18,
		files: 8,
		dbBytes: 0,
	},
	{
		id: 6,
		ts: start + 2000,
		kind: "tool_started",
		callId: "call-search",
		tool: "search",
		argsPreview: '{"query":"conveyor","limit":10}',
	},
	{
		id: 7,
		ts: start + 2048,
		kind: "tool_completed",
		callId: "call-search",
		tool: "search",
		durationMs: 48,
		ok: true,
	},
	{
		id: 8,
		ts: start + 3000,
		kind: "tool_started",
		callId: "call-references",
		tool: "references",
		argsPreview: '{"entity":"FB_Conveyor"}',
	},
	{
		id: 9,
		ts: start + 3084,
		kind: "tool_completed",
		callId: "call-references",
		tool: "references",
		durationMs: 84,
		ok: true,
	},
	{
		id: 10,
		ts: start + 4000,
		kind: "tool_started",
		callId: "call-impact",
		tool: "impact_analysis",
		argsPreview: '{"entity":"FB_SafetyChain","depth":3}',
	},
	{
		id: 11,
		ts: start + 4210,
		kind: "tool_completed",
		callId: "call-impact",
		tool: "impact_analysis",
		durationMs: 210,
		ok: true,
	},
	{
		id: 12,
		ts: start + 5000,
		kind: "tool_started",
		callId: "call-source",
		tool: "get_entity_source",
		argsPreview: '{"entity":"FB_LegacyDrive"}',
	},
	{
		id: 13,
		ts: start + 5031,
		kind: "tool_failed",
		callId: "call-source",
		tool: "get_entity_source",
		durationMs: 31,
		ok: false,
		error:
			"Entity FB_LegacyDrive was not found in the current index. Sync the workspace and check the entity name.",
	},
	{
		id: 14,
		ts: start + 6000,
		kind: "tool_started",
		callId: "call-graph",
		tool: "get_graph",
		argsPreview: '{"root":"PRG_Main","depth":2}',
	},
	{
		id: 15,
		ts: start + 6142,
		kind: "tool_completed",
		callId: "call-graph",
		tool: "get_graph",
		durationMs: 142,
		ok: true,
	},
	{
		id: 16,
		ts: start + 7000,
		kind: "tool_started",
		callId: "call-chain",
		tool: "call_chain",
		argsPreview: '{"from":"PRG_Main","to":"FB_Drive"}',
	},
];

const entities = [
	["PRG_Main", "PROGRAM"],
	["FB_LineController", "FUNCTION_BLOCK"],
	["FB_Conveyor", "FUNCTION_BLOCK"],
	["FB_Drive", "FUNCTION_BLOCK"],
	["FB_SafetyChain", "FUNCTION_BLOCK"],
	["FB_TemperatureLoop", "FUNCTION_BLOCK"],
	["FC_ScaleAnalog", "FUNCTION"],
	["FC_Limit", "FUNCTION"],
	["FB_Valve", "FUNCTION_BLOCK"],
	["FB_AlarmManager", "FUNCTION_BLOCK"],
	["FB_Recipe", "FUNCTION_BLOCK"],
	["M_Initialize", "METHOD"],
];
export const sampleGraph = {
	nodes: entities.map(([label, type]) => ({
		id: label,
		type: type === "FUNCTION_BLOCK" ? "functionBlock" : "program",
		position: { x: 0, y: 0 },
		data: { label, type },
	})),
	edges: [
		[0, 1],
		[0, 4],
		[0, 9],
		[1, 2],
		[1, 5],
		[1, 8],
		[1, 10],
		[2, 3],
		[2, 4],
		[3, 7],
		[5, 6],
		[5, 7],
		[8, 4],
		[9, 4],
	].map(([from, to], index) => ({
		id: `edge-${index}`,
		source: entities[from][0],
		target: entities[to][0],
		label: "CALLS",
	})),
};

export async function mockDashboard(
	page: Page,
	initial: {
		events?: TelemetryEvent[];
		graphStatus?: number;
		empty?: boolean;
	} = {},
) {
	const state = {
		events: [...(initial.events ?? sampleEvents)],
		graphStatus: initial.graphStatus ?? 200,
		graph: initial.empty ? { nodes: [], edges: [] } : sampleGraph,
		health: initial.empty
			? { score: 100, fbCount: 0, prgCount: 0, totalNodes: 0, isolatedNodes: 0 }
			: {
					score: 92,
					fbCount: 8,
					prgCount: 1,
					totalNodes: 12,
					isolatedNodes: 1,
				},
		hotspots: initial.empty
			? []
			: [
					{ name: "FB_SafetyChain", dependents_count: 4 },
					{ name: "FC_Limit", dependents_count: 2 },
					{ name: "FB_Drive", dependents_count: 1 },
				],
		indexRequests: [] as string[],
		exports: 0,
		connections: 0,
		probes: 0,
	};
	const sockets = new Set<WebSocketRoute>();
	await page.routeWebSocket("**/ws", (socket) => {
		state.connections++;
		sockets.add(socket);
		socket.send(JSON.stringify({ type: "events", events: state.events }));
		socket.onMessage((message) => {
			if (JSON.parse(String(message)).type === "replay")
				socket.send(JSON.stringify({ type: "events", events: state.events }));
		});
		socket.onClose(() => sockets.delete(socket));
	});
	await page.route("**/healthz", (route) => {
		state.probes++;
		return route.fulfill({ json: { ok: true, clients: 1 } });
	});
	await page.route("**/api/**", async (route) => {
		const path = new URL(route.request().url()).pathname;
		if (path === "/api/graph/snapshot")
			return route.fulfill({
				status: state.graphStatus,
				json:
					state.graphStatus === 200
						? state.graph
						: {
								error:
									state.graphStatus === 400
										? "No active workspace"
										: "Database is temporarily unavailable",
							},
			});
		if (path === "/api/analytics/health")
			return route.fulfill({ json: state.health });
		if (path === "/api/analytics/hotspots")
			return route.fulfill({ json: state.hotspots });
		if (path === "/api/actions/index") {
			state.indexRequests.push(route.request().postDataJSON().mode);
			return route.fulfill({ json: { ok: true } });
		}
		if (path === "/api/actions/obsidian") {
			state.exports++;
			return route.fulfill({
				json: {
					ok: true,
					filesWritten: 12,
					filesSkipped: 3,
					vaultPath: `${workspace}\\vault`,
				},
			});
		}
		return route.fulfill({
			status: 404,
			json: { error: "Unknown test route" },
		});
	});
	return {
		state,
		emit(events: TelemetryEvent[]) {
			state.events.push(...events);
			for (const socket of sockets)
				socket.send(JSON.stringify({ type: "events", events }));
		},
	};
}
