import type { Entity } from "../st/index.js";

export type EdgeType =
	| "CONTAINS"
	| "USES_TYPE"
	| "CALLS"
	| "EXTENDS"
	| "IMPLEMENTS"
	| "REFERENCES";

export interface Edge {
	id: string;
	source: string;
	target: string;
	type: EdgeType;
	file: string;
}

export function buildEdges(entities: Entity[]): Edge[] {
	const entityIds = new Set(entities.map((entity) => entity.id));
	const edges = new Map<string, Edge>();
	for (const entity of entities) {
		if (!entity.metadata.parent || entity.type === "VARIABLE") continue;
		const parentId = `${entity.file}:${entity.metadata.parent}`;
		if (!entityIds.has(parentId)) continue;
		const id = `${parentId}->${entity.id}`;
		edges.set(id, {
			id,
			source: parentId,
			target: entity.id,
			type: "CONTAINS",
			file: entity.file,
		});
	}
	return [...edges.values()];
}
