/**
 * Utility ST MCP Handlers
 *
 * Handlers: get_version, reset_graph
 */

import { version } from "../../../package.json";
import type { STSQLiteManager } from "../../st/index.js";
import { workspaceManager } from "../workspace-manager.js";
import { ResetGraphSchema } from "./schemas";

/**
 * Report the bundled version and the tools registered by this server.
 */
export async function handleGetVersion(
	toolNames: Iterable<string>,
): Promise<any> {
	return {
		version,
		stTools: true,
		features: [...toolNames],
	};
}

/**
 * Reset the entire graph database.
 */
export async function handleResetGraph(
	args: any,
	getSQLiteManager: () => STSQLiteManager | null,
	resetGraph = (manager: STSQLiteManager) =>
		workspaceManager.resetGraphForManager(manager),
): Promise<any> {
	const { force } = ResetGraphSchema.parse(args);

	const sqliteManager = getSQLiteManager();
	if (!sqliteManager) {
		return {
			success: false,
			deletedEntities: 0,
			deletedRelationships: 0,
			message: "Graph is empty. Call index first to build the graph.",
		};
	}

	if (!force) {
		return {
			success: false,
			deletedEntities: 0,
			deletedRelationships: 0,
			message:
				"WARNING: This will delete all graph data. Set force=true to confirm.",
		};
	}

	const result = await resetGraph(sqliteManager);

	return {
		success: true,
		deletedEntities: result.deletedEntities,
		deletedRelationships: result.deletedRelationships,
		message: `Graph reset complete. Deleted ${result.deletedEntities} entities and ${result.deletedRelationships} relationships.`,
	};
}
