import { buildEdges, type Edge } from "../../graph/index.js";
import type { Entity } from "../entity-extractor";

export interface BuildEdgesResult {
	structuralEdges: Edge[];
}

export function buildEdgesStage(entities: Entity[]): BuildEdgesResult {
	const structuralEdges = buildEdges(entities);
	return { structuralEdges };
}
