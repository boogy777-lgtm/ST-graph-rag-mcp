import type { LSPClient } from "../../lsp/index.js";
import type { STDiagnostic, STSQLiteManager } from "../sqlite-manager";

export async function saveDiagnostics(
	lspClient: LSPClient,
	uri: string,
	filePath: string,
	sqliteManager: STSQLiteManager,
): Promise<void> {
	sqliteManager.replaceDiagnostics(
		filePath,
		await collectDiagnostics(lspClient, uri, filePath),
	);
}

export async function collectDiagnostics(
	lspClient: LSPClient,
	uri: string,
	filePath: string,
): Promise<STDiagnostic[]> {
	const diagnostics = await lspClient.waitForDiagnostics(uri);
	if (diagnostics === undefined) {
		throw new Error(`LSP diagnostics were not published for ${filePath}`);
	}
	return diagnostics.map((diag) => ({
		id: `st:diag:${filePath}:${diag.range.start.line}:${diag.range.start.character}:${diag.message.substring(0, 50)}`,
		file_path: filePath,
		line: diag.range.start.line + 1,
		column: diag.range.start.character + 1,
		severity: diag.severity,
		code: diag.code?.toString(),
		message: diag.message,
		source: diag.source,
		created_at: Date.now(),
	}));
}
