import { existsSync } from "node:fs";
import { resolve } from "node:path";
import {
	type ExportOptions,
	type ExportStats,
	exportObsidianVault,
} from "../obsidian/index.js";
import { STSQLiteManager } from "../st/index.js";

export interface WorkspaceExportOptions extends ExportOptions {
	workspace: string;
}

export async function exportWorkspaceToObsidian(
	options: WorkspaceExportOptions,
): Promise<ExportStats> {
	const dbPath = resolve(options.workspace, ".code-graph-rag", "st-graph.db");
	if (!existsSync(dbPath)) {
		throw new Error(
			`Database not found: ${dbPath}. Run index first to build the graph.`,
		);
	}
	const manager = new STSQLiteManager(dbPath);
	try {
		manager.initialize();
		return await exportObsidianVault(manager, options);
	} finally {
		manager.close();
	}
}
