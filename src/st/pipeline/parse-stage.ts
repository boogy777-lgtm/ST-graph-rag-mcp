import type { LSPClient, LSPSymbol } from "../../lsp/index.js";
import { type Entity, symbolsToEntities } from "../entity-extractor";

export interface ParseResult {
	entities: Entity[];
}

export async function parseStage(
	lspClient: LSPClient,
	uri: string,
	filePath: string,
	comments: string[],
	snapshot?: LSPSymbol[],
): Promise<ParseResult> {
	const symbols = snapshot ?? (await lspClient.getDocumentSymbols(uri));
	const entities = symbolsToEntities(symbols || [], filePath, comments);
	return { entities };
}
