/**
 * Relationship Repository
 *
 * CRUD and query operations for st_relationships table.
 */

import type { Statement } from "bun:sqlite";
import type { STRelationship } from "../st/sqlite-manager";
import type { IDatabase, IRelationshipRepository } from "./interfaces";

type Dependent = {
	id: string;
	name: string;
	pou_type: string;
	file_path: string;
	rel_type: string;
};

export class RelationshipRepository implements IRelationshipRepository {
	private insertStmt: Statement;
	private upsertStmt: Statement;
	private deleteByIdStmt: Statement;
	private getFileByIdStmt: Statement;
	private countByFileStmt: Statement;
	private deleteByFileStmt: Statement;
	private getByFromIdStmt: Statement;
	private getByToIdStmt: Statement;
	private getCallsByFromIdStmt: Statement;
	private getCallsByToIdStmt: Statement;
	private countByTypeStmt: Statement;
	private getRecursiveCallChainStmt: Statement;
	private getAncestorsStmt: Statement;
	private getDescendantsStmt: Statement;
	private getInterfaceImplementersStmt: Statement;
	private getDirectDependentsStmt: Statement;

	constructor(private db: IDatabase) {
		this.insertStmt = db.raw.query(`
			INSERT INTO st_relationships (id, from_id, to_id, type, file_path, line, metadata)
			VALUES ($id, $from_id, $to_id, $type, $file_path, $line, $metadata)
		`);
		this.upsertStmt = db.raw.query(`
			INSERT INTO st_relationships (id, from_id, to_id, type, file_path, line, metadata)
			VALUES (?, ?, ?, ?, ?, ?, ?)
			ON CONFLICT(id) DO UPDATE SET
				from_id = excluded.from_id, to_id = excluded.to_id,
				type = excluded.type, line = excluded.line, metadata = excluded.metadata
			WHERE st_relationships.file_path = excluded.file_path
			RETURNING id
		`);
		this.deleteByIdStmt = db.raw.query(
			`DELETE FROM st_relationships WHERE id = ?`,
		);
		this.getFileByIdStmt = db.raw.query(
			`SELECT file_path FROM st_relationships WHERE id = ?`,
		);
		this.countByFileStmt = db.raw.query(
			`SELECT COUNT(*) AS count FROM st_relationships WHERE file_path = ?`,
		);
		this.deleteByFileStmt = db.raw.query(
			`DELETE FROM st_relationships WHERE file_path = ?`,
		);
		this.getByFromIdStmt = db.raw.query(
			`SELECT * FROM st_relationships WHERE from_id = ?`,
		);
		this.getByToIdStmt = db.raw.query(
			`SELECT * FROM st_relationships WHERE to_id = ?`,
		);
		this.getCallsByFromIdStmt = db.raw.query(
			`SELECT * FROM st_relationships WHERE type = 'CALLS' AND from_id = ?`,
		);
		this.getCallsByToIdStmt = db.raw.query(
			`SELECT * FROM st_relationships WHERE type = 'CALLS' AND to_id = ?`,
		);
		this.countByTypeStmt = db.raw.query(
			`SELECT type, COUNT(*) as count FROM st_relationships GROUP BY type`,
		);
		this.getRecursiveCallChainStmt = db.raw.query(`
			WITH RECURSIVE callers (id, depth) AS (
				SELECT ?, 1
				UNION
				SELECT r.to_id, c.depth + 1
				FROM callers c
				INNER JOIN st_relationships r ON r.from_id = c.id
				WHERE r.type = 'CALLS' AND c.depth < ?
			)
			SELECT DISTINCT r.from_id, r.to_id, r.file_path, r.line, c.depth
			FROM callers c
			INNER JOIN st_relationships r ON r.from_id = c.id
			WHERE r.type = 'CALLS'
			ORDER BY c.depth, r.from_id, r.to_id, r.file_path, r.line
		`);
		this.getAncestorsStmt = db.raw.query(`
			WITH RECURSIVE ancestors AS (
				SELECT p.id, p.name, p.file_path, 1 as depth
				FROM st_pous p
				INNER JOIN st_relationships r ON r.to_id = p.id
				WHERE r.from_id = ? AND r.type = 'EXTENDS'
				UNION
				SELECT p.id, p.name, p.file_path, a.depth + 1
				FROM st_pous p
				INNER JOIN st_relationships r ON r.to_id = p.id
				INNER JOIN ancestors a ON r.from_id = a.id
				WHERE r.type = 'EXTENDS' AND a.depth < ?
			)
			SELECT id, name, file_path, depth FROM ancestors ORDER BY depth, id
		`);
		this.getDescendantsStmt = db.raw.query(`
			WITH RECURSIVE descendants AS (
				SELECT p.id, p.name, p.file_path, 1 as depth
				FROM st_pous p
				INNER JOIN st_relationships r ON r.from_id = p.id
				WHERE r.to_id = ? AND r.type = 'EXTENDS'
				UNION
				SELECT p.id, p.name, p.file_path, d.depth + 1
				FROM st_pous p
				INNER JOIN st_relationships r ON r.from_id = p.id
				INNER JOIN descendants d ON r.to_id = d.id
				WHERE r.type = 'EXTENDS' AND d.depth < ?
			)
			SELECT id, name, file_path, depth FROM descendants ORDER BY depth, id
		`);
		this.getInterfaceImplementersStmt = db.raw.query(`
			SELECT p.id, p.name, p.file_path, p.pou_type
			FROM st_pous p
			INNER JOIN st_relationships r ON r.from_id = p.id
			WHERE r.type = 'IMPLEMENTS' AND r.to_id = ?
			ORDER BY p.name
		`);
		this.getDirectDependentsStmt = db.raw.query(`
			SELECT p.id, p.name, p.pou_type, p.file_path, r.type as rel_type
			FROM st_pous p
			INNER JOIN st_relationships r ON r.from_id = p.id
			WHERE r.to_id = ?
			ORDER BY r.type, p.name
		`);
	}

	insert(rel: STRelationship): void {
		this.insertStmt.run(
			rel.id,
			rel.from_id,
			rel.to_id,
			rel.type,
			rel.file_path,
			rel.line ?? null,
			rel.metadata ?? null,
		);
	}

	upsert(rel: STRelationship): void {
		const row = this.upsertStmt.get(
			rel.id,
			rel.from_id,
			rel.to_id,
			rel.type,
			rel.file_path,
			rel.line ?? null,
			rel.metadata ?? null,
		);
		if (!row)
			throw new Error(`Relationship ID belongs to another file: ${rel.id}`);
	}

	deleteById(id: string): void {
		this.deleteByIdStmt.run(id);
	}

	getFileById(id: string): string | undefined {
		const row = this.getFileByIdStmt.get(id) as { file_path: string } | null;
		return row?.file_path;
	}

	countByFile(filePath: string): number {
		return (this.countByFileStmt.get(filePath) as { count: number }).count;
	}

	deleteByFile(filePath: string): void {
		this.deleteByFileStmt.run(filePath);
	}

	getByEntityId(entityId: string): STRelationship[] {
		const fromRels = this.getByFromIdStmt.all(entityId) as STRelationship[];
		const toRels = this.getByToIdStmt.all(entityId) as STRelationship[];
		return [...fromRels, ...toRels];
	}

	getIncomingCalls(pouId: string): STRelationship[] {
		return this.getCallsByToIdStmt.all(pouId) as STRelationship[];
	}

	getOutgoingCalls(pouId: string): STRelationship[] {
		return this.getCallsByFromIdStmt.all(pouId) as STRelationship[];
	}

	getRecursiveCallChain(pouId: string, maxDepth: number): STRelationship[] {
		if (!Number.isFinite(maxDepth)) {
			throw new RangeError("maxDepth must be finite");
		}
		return this.getRecursiveCallChainStmt.all(
			pouId,
			maxDepth,
		) as STRelationship[];
	}

	getAncestors(
		entityId: string,
		maxDepth: number,
	): Array<{ id: string; name: string; file_path: string; depth: number }> {
		if (!Number.isFinite(maxDepth)) {
			throw new RangeError("maxDepth must be finite");
		}
		return this.getAncestorsStmt.all(entityId, maxDepth) as Array<{
			id: string;
			name: string;
			file_path: string;
			depth: number;
		}>;
	}

	getDescendants(
		entityId: string,
		maxDepth: number,
	): Array<{ id: string; name: string; file_path: string; depth: number }> {
		if (!Number.isFinite(maxDepth)) {
			throw new RangeError("maxDepth must be finite");
		}
		return this.getDescendantsStmt.all(entityId, maxDepth) as Array<{
			id: string;
			name: string;
			file_path: string;
			depth: number;
		}>;
	}

	getInterfaceImplementers(
		typeId: string,
	): Array<{ id: string; name: string; file_path: string; pou_type: string }> {
		return this.getInterfaceImplementersStmt.all(typeId) as Array<{
			id: string;
			name: string;
			file_path: string;
			pou_type: string;
		}>;
	}

	getDirectDependents(entityId: string): Array<{
		id: string;
		name: string;
		pou_type: string;
		file_path: string;
		rel_type: string;
	}> {
		return this.getDirectDependentsStmt.all(entityId) as Array<{
			id: string;
			name: string;
			pou_type: string;
			file_path: string;
			rel_type: string;
		}>;
	}

	getTransitiveDependents(
		entityId: string,
		maxDepth: number,
	): Array<Dependent & { depth: number }> {
		if (!Number.isFinite(maxDepth)) {
			throw new RangeError("maxDepth must be finite");
		}
		const limit = Math.max(1, Math.ceil(maxDepth));
		const visited = new Set([entityId]);
		const emitted = new Map<string, Set<string>>();
		const result: Array<Dependent & { depth: number }> = [];
		let frontier = [entityId];
		for (let depth = 1; depth <= limit && frontier.length > 0; depth++) {
			const next: string[] = [];
			for (let offset = 0; offset < frontier.length; offset += 500) {
				const ids = frontier.slice(offset, offset + 500);
				const placeholders = ids.map(() => "?").join(",");
				const rows = this.db.raw
					.query<Dependent, (string | number)[]>(`
					SELECT DISTINCT p.id, p.name, p.pou_type, p.file_path, r.type as rel_type
					FROM st_relationships r
					INNER JOIN st_pous p ON p.id = r.from_id
					WHERE r.to_id IN (${placeholders})
						AND (? = 1 OR r.type != 'CONTAINS')
				`)
					.all(...ids, depth === 1 ? 1 : 0);
				for (const row of rows) {
					if (row.id === entityId) continue;
					let types = emitted.get(row.id);
					if (!types) {
						types = new Set<string>();
						emitted.set(row.id, types);
					}
					if (!types.has(row.rel_type)) {
						types.add(row.rel_type);
						result.push({ ...row, depth });
					}
					if (!visited.has(row.id)) {
						visited.add(row.id);
						next.push(row.id);
					}
				}
			}
			frontier = next;
		}
		return result.sort((a, b) => {
			if (a.depth !== b.depth) return a.depth - b.depth;
			for (const key of ["name", "id", "rel_type"] as const) {
				if (a[key] !== b[key]) return a[key] < b[key] ? -1 : 1;
			}
			return 0;
		});
	}

	countByType(): Record<string, number> {
		const rows = this.countByTypeStmt.all() as Array<{
			type: string;
			count: number;
		}>;
		const map: Record<string, number> = {};
		for (const row of rows) {
			map[row.type] = row.count;
		}
		return map;
	}
}
