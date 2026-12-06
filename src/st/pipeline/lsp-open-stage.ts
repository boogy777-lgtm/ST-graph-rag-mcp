import {
	type LSPClient,
	LSPReadyPoller,
	type LSPSymbol,
} from "../../lsp/index.js";

export interface LSPOpenResult {
	lspClient: LSPClient;
	documentOpened: boolean;
	symbols: LSPSymbol[];
	iterations: number;
}

export async function lspOpenStage(
	lspClient: LSPClient,
	uri: string,
	content: string,
): Promise<LSPOpenResult> {
	await lspClient.openDocument(uri, content);
	const { symbols, iterations } = await new LSPReadyPoller(
		lspClient,
	).waitForDocumentSnapshot(uri);
	return { lspClient, documentOpened: true, symbols, iterations };
}
