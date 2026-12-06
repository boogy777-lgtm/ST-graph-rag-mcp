/**
 * WorkspaceManager — centralized state management for MCP server.
 *
 * Replaces module-level mutable globals (indexers, sqliteManagers, lastStats, activeWorkspace)
 * with a testable, encapsulated class using WorkspaceContext.
 *
 * Singleton pattern is justified here because the state is inherently process-level
 * (LSP clients, SQLite connections).
 */

import { existsSync, mkdirSync } from "fs";
import { dirname, resolve } from "path";
import {
	type BatchIndexer,
	type IndexStats,
	STIndexer,
	STSQLiteManager,
} from "../st/index.js";
import type { IndexerHooks } from "../telemetry/domain/ports";
import { noopHooks } from "../telemetry/domain/ports";

/**
 * Per-workspace context — всё состояние для одной директории.
 */
class WorkspaceContext {
	indexer: STIndexer | null = null;
	sqliteManager: STSQLiteManager | null = null;
	lastStats: IndexStats | null = null;
	batchIndexer: BatchIndexer | null = null;
	indexerStarting: Promise<STIndexer | null> | null = null;
	lspPath: string | null = null;

	constructor(
		public workspaceDir: string,
		public dbPath: string,
	) {}
}

/**
 * WorkspaceManager — инкапсуляция глобального состояния.
 */
export class WorkspaceManager {
	private readonly contexts = new Map<string, WorkspaceContext>();
	private activeWorkspace: string = process.cwd();
	private indexerHooks: IndexerHooks = noopHooks;
	private shuttingDown = false;

	constructor(
		private readonly createIndexer: (
			lspPath: string,
			workspace: string,
			manager: STSQLiteManager,
			hooks: IndexerHooks,
		) => STIndexer = (lspPath, workspace, manager, hooks) =>
			new STIndexer(lspPath, workspace, undefined, hooks, manager),
	) {}

	/**
	 * Inject telemetry hooks. Defaults to no-op (no telemetry).
	 * Called once at boot from src/index.ts after startTelemetry().
	 */
	setIndexerHooks(hooks: IndexerHooks): void {
		this.indexerHooks = hooks;
	}

	// === Workspace management ===

	resolveWs(workspace?: string): string {
		return resolve(workspace || this.activeWorkspace);
	}

	private getContext(workspace?: string): WorkspaceContext | undefined {
		return this.contexts.get(this.resolveWs(workspace));
	}

	private getOrCreateContext(workspace: string): WorkspaceContext {
		const ws = resolve(workspace);
		let ctx = this.contexts.get(ws);
		if (!ctx) {
			const dbPath = resolve(ws, ".code-graph-rag", "st-graph.db");
			ctx = new WorkspaceContext(ws, dbPath);
			this.contexts.set(ws, ctx);
		}
		return ctx;
	}

	setActiveWorkspace(workspace: string): void {
		this.activeWorkspace = resolve(workspace);
	}

	getActiveWorkspace(): string {
		return this.activeWorkspace;
	}

	// === SQLite Manager (dual-path recovery) ===

	/**
	 * Dual-path: hot-cache (in-memory indexer) → cold-cache (direct DB from disk).
	 */
	getSQLiteManager(workspace?: string): STSQLiteManager | null {
		if (this.shuttingDown) return null;
		const ws = this.resolveWs(workspace);
		const ctx = this.getContext(ws);

		// Path 1: in-memory indexer (hot-cache)
		if (ctx?.indexer) {
			const mgr = ctx.indexer.getSQLiteManager();
			if (mgr) return mgr;
		}

		// Path 2: direct SQLite from disk (survives process restart)
		if (ctx?.sqliteManager) return ctx.sqliteManager;

		const dbPath = resolve(ws, ".code-graph-rag", "st-graph.db");
		if (!existsSync(dbPath)) {
			mkdirSync(dirname(dbPath), { recursive: true });
		}

		const manager = new STSQLiteManager(dbPath);
		try {
			manager.initialize();
			const newCtx = this.getOrCreateContext(ws);
			newCtx.sqliteManager = manager;
			return manager;
		} catch (err) {
			manager.close();
			console.error(`[WorkspaceManager] Failed to open DB at ${dbPath}:`, err);
			return null;
		}
	}

	// === Indexer (lazy reconstruction) ===

	/**
	 * Dual-path: hot-cache → lazy reconstruction from DB meta.
	 */
	getIndexer(workspace?: string): Promise<STIndexer | null> {
		return this.getOrCreateIndexer(this.resolveWs(workspace));
	}

	async getOrCreateIndexer(
		workspace: string,
		lspPath?: string,
		fallbackLspPath?: string,
	): Promise<STIndexer | null> {
		if (this.shuttingDown)
			throw new Error("Workspace manager is shutting down");
		const ws = this.resolveWs(workspace);
		const ctx = this.getOrCreateContext(ws);
		if (lspPath && ctx.lspPath && lspPath !== ctx.lspPath) {
			throw new Error(
				"This workspace already has a configured LSP. Restart the server before changing its executable.",
			);
		}
		if (ctx.indexer) return ctx.indexer;
		if (ctx.indexerStarting) return ctx.indexerStarting;
		const manager = this.getSQLiteManager(ws);
		if (!manager) throw new Error(`Unable to open workspace database: ${ws}`);
		const previousExecutable = manager.getMeta("lspPath");
		const executable = lspPath || previousExecutable || fallbackLspPath;
		if (!executable) return null;
		ctx.lspPath = executable;
		const indexer = this.createIndexer(
			executable,
			ws,
			manager,
			this.indexerHooks,
		);
		const start = async () => {
			try {
				await indexer.start();
				if (previousExecutable !== executable) {
					manager.transaction(() => {
						for (const file of manager.getAllFiles())
							manager.markFileDirty(file.path);
						manager.setMeta("lspPath", executable);
					});
				}
				ctx.indexer = indexer;
				return indexer;
			} catch (error) {
				await indexer.stop();
				ctx.sqliteManager = null;
				ctx.lspPath = null;
				throw error;
			}
		};
		ctx.indexerStarting = start();
		try {
			return await ctx.indexerStarting;
		} finally {
			ctx.indexerStarting = null;
		}
	}

	async resetGraphForManager(
		manager: STSQLiteManager,
	): Promise<{ deletedEntities: number; deletedRelationships: number }> {
		for (const ctx of this.contexts.values()) {
			if (
				ctx.sqliteManager !== manager &&
				ctx.indexer?.getSQLiteManager() !== manager
			)
				continue;
			const indexer =
				ctx.indexer ?? (ctx.indexerStarting ? await ctx.indexerStarting : null);
			if (indexer) return indexer.resetGraph();
			return manager.resetGraph();
		}
		return manager.resetGraph();
	}

	// === Batch Indexer ===

	getBatchIndexer(workspace?: string): BatchIndexer | null {
		return this.getContext(this.resolveWs(workspace))?.batchIndexer ?? null;
	}

	setBatchIndexer(batchIndexer: BatchIndexer | null, workspace?: string): void {
		const ws = this.resolveWs(workspace);
		if (batchIndexer) {
			const ctx = this.getOrCreateContext(ws);
			ctx.batchIndexer = batchIndexer;
		} else {
			const ctx = this.getContext(ws);
			if (ctx) ctx.batchIndexer = null;
		}
	}

	// === Stats ===

	getLastStats(workspace?: string): IndexStats | null {
		return this.getContext(this.resolveWs(workspace))?.lastStats ?? null;
	}

	setLastStats(workspace: string, stats: IndexStats): void {
		this.getOrCreateContext(workspace).lastStats = stats;
	}

	// === Path Normalization ===

	/**
	 * Recursively normalizes absolute paths to workspace-relative paths.
	 * Skipped if MCP_ABSOLUTE_PATHS=1.
	 */
	normalizePaths(obj: unknown, workspaceDir: string): unknown {
		if (process.env.MCP_ABSOLUTE_PATHS === "1") return obj;
		if (typeof obj !== "object" || obj === null) return obj;

		const ws = workspaceDir.replace(/\\/g, "/") + "/";

		if (Array.isArray(obj)) {
			return obj.map((item) => this.normalizePaths(item, workspaceDir));
		}

		const result: Record<string, unknown> = {};
		for (const [key, value] of Object.entries(obj)) {
			if (typeof value === "string") {
				const normalized = value.replace(/\\/g, "/");
				if (normalized.startsWith(ws)) {
					result[key] = normalized.slice(ws.length);
				} else {
					result[key] = value;
				}
			} else if (typeof value === "object") {
				result[key] = this.normalizePaths(value, workspaceDir);
			} else {
				result[key] = value;
			}
		}
		return result;
	}

	// === Shutdown ===

	async shutdownAll(): Promise<void> {
		this.shuttingDown = true;
		for (const [dir, ctx] of this.contexts) {
			try {
				await ctx.indexerStarting;
			} catch (error) {
				console.error(
					`[WorkspaceManager] Indexer startup failed for ${dir}:`,
					error,
				);
			}
			try {
				await ctx.batchIndexer?.cleanup();
			} catch (error) {
				console.error(
					`[WorkspaceManager] Failed to abort workspace ${dir}:`,
					error,
				);
			}
			try {
				await ctx.indexer?.stop();
			} catch (error) {
				console.error(
					`[WorkspaceManager] Failed to stop workspace ${dir}:`,
					error,
				);
			} finally {
				ctx.sqliteManager?.close();
			}
		}
		this.contexts.clear();
	}
}

/**
 * Singleton instance (process-level state).
 */
export const workspaceManager = new WorkspaceManager();
