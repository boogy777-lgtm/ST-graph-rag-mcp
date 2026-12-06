/**
 * Telemetry Composition Root
 *
 * Wires together: TelemetryBus + WsServer + PortFile, and returns a single
 * handle that the MCP entry point (`src/index.ts`) can start at boot and
 * stop on shutdown.
 *
 * Side effects on start:
 *   - Writes <cwd>/.code-graph-rag/ui.port with { port, pid, startedAt }
 *   - Listens on 127.0.0.1:<random> for the WS dashboard
 *
 * Side effects on stop:
 *   - Stops Bun.serve (closes all WS connections)
 *   - Removes the port file
 *   - Drains the bus one last time
 */

import { TelemetryBus } from "./application/telemetry-bus.js";
import type { IndexerHooks } from "./domain/ports.js";
import { hooksToEventSink } from "./domain/ports.js";
import { PortFile } from "./infrastructure/port-file.js";
import {
	fanOutSink,
	startWsServer,
	type WsServerHandle,
} from "./infrastructure/ws-server.js";

export type { IndexerHooks };

export interface TelemetryHandle {
	readonly port: number;
	readonly url: string;
	readonly hooks: IndexerHooks;
	/** Direct access to the bus for in-process publishers (e.g. middleware). */
	readonly bus: TelemetryBus;
	stop(): void;
}

export interface StartTelemetryOptions {
	readonly busCapacity?: number;
	readonly batchIntervalMs?: number;
	readonly portFilePath?: string;
	readonly now?: () => number;
	readonly getDb?: () => any;
	readonly getActiveWorkspace?: () => string | null;
	readonly onIndexAction?: (
		mode: "incremental" | "full" | "wipe",
	) => Promise<void>;
	readonly onObsidianExport?: () => Promise<any>;
}

export function startTelemetry(
	opts: StartTelemetryOptions = {},
): TelemetryHandle {
	const portFile = new PortFile(opts.portFilePath);
	const startedAt = (opts.now ?? Date.now)();

	// Phase 1: construct WS server first so we know the assigned port.
	// We pass a placeholder bus; the real sink is wired after construction.
	let busRef: TelemetryBus | null = null;

	const ws: WsServerHandle = startWsServer({
		getDb: opts.getDb ?? (() => null),
		getActiveWorkspace: opts.getActiveWorkspace ?? (() => null),
		onIndexAction: opts.onIndexAction,
		onObsidianExport: opts.onObsidianExport,
		get bus(): TelemetryBus {
			if (!busRef) throw new Error("[Telemetry] bus not yet constructed");
			return busRef;
		},
		onClientConnected: (remote) => {
			busRef?.publish({ kind: "ws_client_connected", remote });
		},
		onClientDisconnected: (remote) => {
			busRef?.publish({ kind: "ws_client_disconnected", remote });
		},
	});

	let bus: TelemetryBus | null = null;
	let rollbackPortFiles: (() => void) | undefined;
	try {
		// Phase 2: build the bus, sink = WS fan-out.
		bus = new TelemetryBus({
			capacity: opts.busCapacity,
			batchIntervalMs: opts.batchIntervalMs,
			now: opts.now,
			sink: fanOutSink(ws.server),
		});
		busRef = bus;
		bus.start();

		// Phase 3: write port file and announce startup.
		rollbackPortFiles = portFile.write({
			port: ws.port,
			pid: process.pid,
			startedAt,
		});

		bus.publish({
			kind: "server_started",
			pid: process.pid,
			bunVersion: Bun.version,
			uiPort: ws.port,
		});

		const activeBus = bus;
		// Phase 4: expose IndexerHooks wired through the bus.
		const hooks: IndexerHooks = hooksToEventSink((draft) =>
			activeBus.publish(draft),
		);

		return {
			port: ws.port,
			url: ws.url,
			hooks,
			bus,
			stop(): void {
				activeBus.publish({ kind: "server_stopped", reason: "manual" });
				activeBus.stop();
				ws.stop();
				portFile.remove();
			},
		};
	} catch (error) {
		try {
			bus?.stop();
		} finally {
			try {
				ws.stop();
			} finally {
				rollbackPortFiles?.();
			}
		}
		throw error;
	}
}
