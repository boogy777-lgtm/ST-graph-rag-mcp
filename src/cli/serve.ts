import path from "node:path";
import { Server } from "@modelcontextprotocol/sdk/server/index.js";
import { StdioServerTransport } from "@modelcontextprotocol/sdk/server/stdio.js";
import {
	CallToolRequestSchema,
	ListToolsRequestSchema,
} from "@modelcontextprotocol/sdk/types.js";
import { version } from "../../package.json";
import {
	getResourceCount,
	getSTToolDefinitions,
	handleSTToolCall,
	registerResources,
	setTelemetrySink,
	workspaceManager,
} from "../mcp/index.js";
import { exportObsidianVault } from "../obsidian/index.js";
import { buildCompositeReporter } from "../reporters/index.js";
import { BatchIndexer } from "../st/index.js";
import { startTelemetry, type TelemetryHandle } from "../telemetry/index.js";

function createMcpServer(): Server {
	const server = new Server(
		{
			name: "st-only-mcp-server",
			version,
		},
		{
			capabilities: {
				tools: {},
				resources: {},
			},
		},
	);

	registerResources(server, () => workspaceManager.getSQLiteManager());

	// Tool definitions — 20 from st-tools.ts (P5 adds obsidian_export → 21)
	const toolDefinitions = getSTToolDefinitions();

	// List tools handler
	server.setRequestHandler(ListToolsRequestSchema, async () => {
		return { tools: toolDefinitions };
	});

	// Call tool handler — delegates to st-tools.ts dispatcher
	server.setRequestHandler(CallToolRequestSchema, async (request) => {
		const { name: toolName, arguments: args } = request.params;
		const token = (request.params as any)._meta?.progressToken;
		const reporter = buildCompositeReporter(server, token);

		try {
			const result = await handleSTToolCall(toolName, args, reporter);

			if (result && result.error) {
				return {
					content: [{ type: "text", text: JSON.stringify(result) }],
					isError: true,
				};
			}

			return {
				content: [{ type: "text", text: JSON.stringify(result) }],
			};
		} catch (error) {
			const errorMessage =
				error instanceof Error ? error.message : String(error);
			return {
				content: [
					{
						type: "text",
						text: JSON.stringify({ success: false, error: errorMessage }),
					},
				],
				isError: true,
			};
		}
	});
	return server;
}

export async function serveMcp(): Promise<void> {
	const server = createMcpServer();
	let telemetry: TelemetryHandle | null = null;
	let stopped!: () => void;
	const closed = new Promise<void>((resolve) => {
		stopped = resolve;
	});
	let shutdownPromise: Promise<void> | null = null;
	const shutdown = (): Promise<void> => {
		if (shutdownPromise) return shutdownPromise;
		shutdownPromise = (async () => {
			process.off("SIGINT", requestShutdown);
			process.off("SIGTERM", requestShutdown);
			process.stdin.off("end", requestShutdown);
			setTelemetrySink(null);
			try {
				telemetry?.stop();
			} catch (error) {
				console.error("[Shutdown] telemetry stop failed:", error);
			}
			try {
				await workspaceManager.shutdownAll();
			} catch (error) {
				console.error("[Shutdown] workspace shutdown failed:", error);
			}
			try {
				await server.close();
			} catch (error) {
				console.error("[Shutdown] transport close failed:", error);
			}
			stopped();
		})();
		return shutdownPromise;
	};
	const requestShutdown = () => {
		void shutdown();
	};
	process.once("SIGINT", requestShutdown);
	process.once("SIGTERM", requestShutdown);
	process.stdin.once("end", requestShutdown);
	server.onclose = requestShutdown;
	try {
		const toolCount = getSTToolDefinitions().length;
		const resourceCount = getResourceCount();
		const startingIndexWorkspaces = new Set<string>();
		console.error(`Starting ST MCP Server...`);
		console.error(`Tools available: ${toolCount} total`);
		console.error(
			`Resources available: ${resourceCount.total} total (${resourceCount.static} static, ${resourceCount.templates} templates)`,
		);

		// Boot the telemetry dashboard (WS server on 127.0.0.1, random port).
		// This must happen BEFORE connecting stdio, so any startup failures
		// surface before we block on the MCP transport.
		telemetry = startTelemetry({
			getActiveWorkspace: () => workspaceManager.getActiveWorkspace() || null,
			getDb: () => {
				const wsDir = workspaceManager.getActiveWorkspace();
				if (!wsDir) return null;
				const mgr = workspaceManager.getSQLiteManager(wsDir);
				return mgr ? mgr.getDb() : null;
			},
			onIndexAction: async (mode) => {
				const wsDir = workspaceManager.getActiveWorkspace();
				if (!wsDir) throw new Error("No active workspace to index");
				if (mode !== "incremental" && mode !== "full" && mode !== "wipe")
					throw new Error("Unsupported indexing mode");
				if (startingIndexWorkspaces.has(wsDir))
					throw new Error(
						"Indexing is already starting. Wait for its progress before retrying.",
					);
				startingIndexWorkspaces.add(wsDir);
				try {
					if (!workspaceManager.getSQLiteManager(wsDir))
						throw new Error("SQLite DB not initialized for workspace");
					let batchIndexer = workspaceManager.getBatchIndexer(wsDir);
					if (!batchIndexer) {
						const lspPathResolved = process.env.TRUST_LSP_PATH;
						const indexer = await workspaceManager.getOrCreateIndexer(
							wsDir,
							lspPathResolved,
							"bin/trust-lsp.exe",
						);
						if (!indexer)
							throw new Error("Unable to initialize workspace indexer");
						batchIndexer = workspaceManager.getBatchIndexer(wsDir);
						if (!batchIndexer) {
							batchIndexer = new BatchIndexer(wsDir, indexer);
							workspaceManager.setBatchIndexer(batchIndexer, wsDir);
						}
					}
					if (
						batchIndexer
							.listSessions()
							.some(
								(session) =>
									session.status === "running" || session.status === "idle",
							)
					)
						throw new Error(
							"Indexing is already running for this workspace. Wait until it finishes.",
						);
					const result = await batchIndexer.startSession({
						directory: wsDir,
						incremental: mode === "incremental",
						fullScan: mode === "full",
						reset: mode === "wipe",
					});
					if (
						result.error ||
						(result.status !== "running" && result.status !== "completed")
					)
						throw new Error(
							result.error || `Indexing did not start (${result.status}).`,
						);
				} finally {
					startingIndexWorkspaces.delete(wsDir);
				}
			},
			onObsidianExport: async () => {
				const wsDir = workspaceManager.getActiveWorkspace();
				if (!wsDir) throw new Error("No active workspace for export");
				const sqliteManager = workspaceManager.getSQLiteManager(wsDir);
				if (!sqliteManager) throw new Error("SQLite DB not initialized");

				const outDir = path.resolve(wsDir, "obsidian-vault");
				return exportObsidianVault(sqliteManager, {
					vaultPath: outDir,
					mode: "incremental",
					includeMermaid: true,
				});
			},
		});

		// Wire the telemetry sink for the AI-Radar middleware.
		// Tool registrations are static (st-tools.ts → ToolDispatcher wraps each
		// handler with `withTelemetry`), but the bus instance is created here.
		// Setting the sink now means every subsequent tool call emits
		// tool_started → tool_completed/tool_failed events onto the bus.
		setTelemetrySink((draft) => {
			telemetry?.bus.publish(draft);
		});

		// Make the hooks available to the indexer. WorkspaceManager will pass them
		// into every STIndexer it constructs (cold-path reconstruction included).
		workspaceManager.setIndexerHooks(telemetry.hooks);

		console.error(`Telemetry UI available at: ${telemetry.url}`);

		const transport = new StdioServerTransport();
		await server.connect(transport);

		console.error("ST MCP server running on stdio transport");
		await closed;
	} catch (error) {
		await shutdown();
		throw error;
	}
}
