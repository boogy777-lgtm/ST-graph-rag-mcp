import { fileURLToPath } from "node:url";
import type { LSPClient, LSPRange } from "../../lsp/index.js";
import {
	extractCallCandidates,
	isStandardCallName,
} from "../call-extractor.js";
import type {
	STPOU,
	STSymbolicReference,
	STVariable,
} from "../sqlite-manager.js";
import { namedType } from "../type-reference.js";

export async function collectCallReferences(
	client: Pick<
		LSPClient,
		"prepareCallHierarchy" | "getCallHierarchyOutgoingCalls"
	>,
	uri: string,
	content: string,
	pous: STPOU[],
	variables: STVariable[],
	filePath: string,
): Promise<STSymbolicReference[]> {
	const references = new Map<string, STSymbolicReference>();
	const semanticSites = new Map<string, LSPRange[]>();
	const lines = content.split("\n");
	const orderedPous = [...pous].sort((a, b) => a.start_line - b.start_line);
	const variablesByPou = new Map<string, Map<string, string>>();
	for (const variable of variables) {
		const type = namedType(variable.var_type);
		if (!type) continue;
		let names = variablesByPou.get(variable.pou_id);
		if (!names) {
			names = new Map();
			variablesByPou.set(variable.pou_id, names);
		}
		names.set(variable.name.toUpperCase(), type);
	}
	const add = (
		pou: STPOU,
		targetName: string,
		line: number,
		context: string,
		targetFile?: string,
	) => {
		const id = `st:rel:call:${filePath}:${pou.name}:${targetName.toUpperCase()}:${line}`;
		if (references.has(id) && context !== "lsp_callHierarchy") return;
		references.set(id, {
			id,
			from_id: pou.id,
			target_name: targetName,
			target_kind: "pou",
			target_file: targetFile,
			type: "CALLS",
			file_path: filePath,
			line,
			metadata: JSON.stringify({ context }),
		});
	};

	for (const pou of pous) {
		const text = lines[pou.start_line - 1] ?? "";
		const position = {
			line: pou.start_line - 1,
			character: Math.max(0, text.indexOf(pou.name)),
		};
		// Semantic requests can wait for the first workspace index pass. Keep the
		// client's configured timeout instead of imposing a one-second startup limit.
		const items = await client.prepareCallHierarchy(uri, position);
		for (const item of items ?? []) {
			const outgoing = await client.getCallHierarchyOutgoingCalls(item);
			for (const call of outgoing ?? []) {
				const targetName = call.to.name.split(" (", 1)[0];
				if (isStandardCallName(targetName)) continue;
				const sites = semanticSites.get(pou.id) ?? [];
				sites.push(...call.fromRanges);
				semanticSites.set(pou.id, sites);
				let targetFile: string | undefined;
				if (call.to.uri.startsWith("file:")) {
					try {
						targetFile = fileURLToPath(call.to.uri);
					} catch {
						continue;
					}
				}
				const ranges =
					call.fromRanges.length > 0
						? call.fromRanges
						: [{ start: { line: pou.start_line - 1 } }];
				for (const range of ranges)
					add(
						pou,
						targetName,
						range.start.line + 1,
						"lsp_callHierarchy",
						targetFile,
					);
			}
		}
	}

	for (const call of extractCallCandidates(content)) {
		let low = 0;
		let high = orderedPous.length;
		while (low < high) {
			const middle = (low + high) >>> 1;
			if (orderedPous[middle].start_line <= call.line) low = middle + 1;
			else high = middle;
		}
		const pou = orderedPous[low - 1];
		if (!pou || call.line > (pou.end_line ?? Infinity)) continue;
		const line = call.line - 1;
		if (
			(semanticSites.get(pou.id) ?? []).some(
				(range) =>
					line >= range.start.line &&
					line <= range.end.line &&
					call.character + call.calleeName.length >
						(line === range.start.line ? range.start.character : 0) &&
					call.character <
						(line === range.end.line ? range.end.character : Infinity),
			)
		)
			continue;
		const targetName =
			variablesByPou.get(pou.id)?.get(call.calleeName.toUpperCase()) ??
			call.calleeName;
		if (!isStandardCallName(targetName))
			add(pou, targetName, call.line, "source_candidate");
	}
	return [...references.values()];
}
