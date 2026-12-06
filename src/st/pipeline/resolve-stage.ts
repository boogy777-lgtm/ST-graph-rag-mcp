import type { Edge } from "../../graph/index.js";
import type { Entity } from "../entity-extractor.js";
import type {
	STPOU,
	STRelationship,
	STSQLiteManager,
	STSymbolicReference,
	STType,
	STVariable,
} from "../sqlite-manager.js";
import { namedType } from "../type-reference.js";

type VarsByScope = Map<
	string,
	{
		direction: string;
		variables: { name: string; varType: string; line: number }[];
	}[]
>;
type ExtendsImplements = Map<
	string,
	{ extends?: string; implements?: string[] }
>;

export interface ResolveResult {
	pous: STPOU[];
	variables: STVariable[];
	types: STType[];
	relationships: STRelationship[];
	references: STSymbolicReference[];
}

export function resolveStage(
	entities: Entity[],
	structuralEdges: Edge[],
	varsByScope: VarsByScope,
	extendsImplements: ExtendsImplements,
	pouEndLines: Map<string, number>,
	filePath: string,
	_sqliteManager?: STSQLiteManager,
): ResolveResult {
	const pous: STPOU[] = [];
	const variables: STVariable[] = [];
	const types: STType[] = [];
	const entityIds = new Map<string, string>();
	const pouByName = new Map<string, STPOU>();
	const references = new Map<string, STSymbolicReference>();
	const now = Date.now();

	for (const entity of entities) {
		if (entity.type === "VARIABLE") continue;
		if (entity.type === "TYPE" || entity.type === "ENUM") {
			const id = `st:type:${filePath}:${entity.name}`;
			types.push({
				id,
				name: entity.name,
				type_kind: entity.type === "ENUM" ? "ENUM" : "TYPE",
				file_path: filePath,
				start_line: entity.line,
				created_at: now,
			});
			entityIds.set(entity.id, id);
			continue;
		}
		const inheritance = extendsImplements.get(entity.name);
		const pou: STPOU = {
			id: `st:${filePath}:${entity.name}`,
			name: entity.name,
			pou_type: entity.type,
			file_path: filePath,
			start_line: entity.line,
			end_line: pouEndLines.get(entity.name),
			namespace: entity.metadata.parent,
			extends: inheritance?.extends,
			implements: inheritance?.implements
				? JSON.stringify(inheritance.implements)
				: undefined,
			signature: entity.signature,
			created_at: now,
			updated_at: now,
		};
		pous.push(pou);
		pouByName.set(entity.name.toUpperCase(), pou);
		entityIds.set(entity.id, pou.id);
	}

	for (const [pouName, groups] of varsByScope) {
		const pou = pouByName.get(pouName.toUpperCase());
		if (!pou) continue;
		for (const group of groups) {
			for (const variable of group.variables) {
				variables.push({
					id: `st:var:${pou.id}:${variable.name}`,
					pou_id: pou.id,
					name: variable.name,
					direction: group.direction,
					var_type: variable.varType,
					start_line: variable.line,
				});
				const targetName = namedType(variable.varType);
				if (!targetName) continue;
				const id = `st:rel:uses-type:${pou.id}:${targetName.toUpperCase()}`;
				if (!references.has(id))
					references.set(id, {
						id,
						from_id: pou.id,
						target_name: targetName,
						target_kind: "any",
						type: "USES_TYPE",
						file_path: filePath,
						line: variable.line,
					});
			}
		}
	}

	const relationships: STRelationship[] = [];
	for (const edge of structuralEdges) {
		const from = entityIds.get(edge.source);
		const to = entityIds.get(edge.target);
		if (from && to)
			relationships.push({
				id: `st:rel:${edge.id}`,
				from_id: from,
				to_id: to,
				type: edge.type,
				file_path: filePath,
			});
	}

	for (const [pouName, inheritance] of extendsImplements) {
		const pou = pouByName.get(pouName.toUpperCase());
		if (!pou) continue;
		const add = (name: string, type: "EXTENDS" | "IMPLEMENTS") => {
			const id = `st:rel:${type.toLowerCase()}:${filePath}:${pou.name}:${name}`;
			references.set(id, {
				id,
				from_id: pou.id,
				target_name: name,
				target_kind: "any",
				type,
				file_path: filePath,
			});
		};
		if (inheritance.extends) add(inheritance.extends, "EXTENDS");
		for (const name of inheritance.implements ?? []) add(name, "IMPLEMENTS");
	}
	return {
		pous,
		variables,
		types,
		relationships,
		references: [...references.values()],
	};
}
