/**
 * Unit of Work
 *
 * Coordinates multiple repositories for atomic transactions.
 * Provides bulkInsertFileData for per-file atomic writes.
 */

import type {
	STPOU,
	STRelationship,
	STSymbolicReference,
	STType,
	STVariable,
	STVariableList,
} from "../st/index.js";
import { DiagnosticRepository } from "./diagnostic-repository";
import { FieldRepository, type STField } from "./field-repository";
import { FileRepository } from "./file-repository";
import { GraphRepository } from "./graph-repository";
import { INDEX_FORMAT_VERSION } from "./index-format";
import type { BulkInsertResult, IDatabase } from "./interfaces";
import { MetricsRepository } from "./metrics-repository";
import { POURepository } from "./pou-repository";
import { RelationshipRepository } from "./relationship-repository";
import {
	referenceFileKey,
	SymbolicReferenceRepository,
} from "./symbolic-reference-repository";
import { TypeRepository } from "./type-repository";
import { VariableRepository } from "./variable-repository";

export class UnitOfWork {
	readonly pou: POURepository;
	readonly variable: VariableRepository;
	readonly type: TypeRepository;
	readonly field: FieldRepository;
	readonly relationship: RelationshipRepository;
	readonly file: FileRepository;
	readonly diagnostic: DiagnosticRepository;
	readonly graph: GraphRepository;
	readonly metrics: MetricsRepository;
	readonly symbolicReference: SymbolicReferenceRepository;

	constructor(private db: IDatabase) {
		this.pou = new POURepository(db);
		this.variable = new VariableRepository(db);
		this.type = new TypeRepository(db);
		this.field = new FieldRepository(db);
		this.relationship = new RelationshipRepository(db);
		this.file = new FileRepository(db);
		this.diagnostic = new DiagnosticRepository(db);
		this.graph = new GraphRepository(db);
		this.metrics = new MetricsRepository(db);
		this.symbolicReference = new SymbolicReferenceRepository(db);
	}

	transaction<T>(fn: () => T): T {
		return this.db.transaction(fn);
	}

	bulkInsertFileData(
		filePath: string,
		hash: string,
		pous: STPOU[],
		variableLists: STVariableList[],
		variables: STVariable[],
		types: STType[],
		relationships: STRelationship[],
		fields: STField[],
		references: STSymbolicReference[] = [],
	): BulkInsertResult {
		const skipped = { skippedVars: 0, skippedRels: 0, skippedFields: 0 };
		this.transaction(() => {
			for (const rows of [
				pous,
				types,
				variableLists,
				relationships,
				fields,
				references,
			]) {
				const ids = new Set<string>();
				for (const row of rows) {
					if (row.file_path !== filePath) {
						throw new Error(`Entity belongs to another file: ${row.id}`);
					}
					if (ids.has(row.id))
						throw new Error(`Duplicate entity ID: ${row.id}`);
					ids.add(row.id);
				}
			}
			const directIds = new Set(
				relationships.map((relationship) => relationship.id),
			);
			for (const reference of references) {
				if (directIds.has(reference.id)) {
					throw new Error(
						`Relationship and symbolic reference share an ID: ${reference.id}`,
					);
				}
			}

			const oldPous = this.pou.getIdentitiesByFile(filePath);
			const oldTypes = this.type.getIdentitiesByFile(filePath);
			const changedNames = new Set<string>();
			this.collectChangedNames(oldPous, pous, changedNames);
			this.collectChangedNames(oldTypes, types, changedNames);

			this.relationship.deleteByFile(filePath);
			this.symbolicReference.deleteByFile(filePath);
			this.variable.deleteByFile(filePath);
			this.variable.deleteListsByFile(filePath);
			this.field.deleteByFile(filePath);

			const pouIds = new Set(pous.map((pou) => pou.id));
			const typeIds = new Set(types.map((type) => type.id));
			for (const previous of oldPous) {
				if (!pouIds.has(previous.id)) this.pou.deleteById(previous.id);
			}
			for (const previous of oldTypes) {
				if (!typeIds.has(previous.id)) this.type.deleteById(previous.id);
			}
			for (const pou of pous) this.pou.upsert(pou);
			for (const type of types) this.type.upsert(type);
			for (const list of variableLists) this.variable.insertList(list);

			const pouExists = this.cachedExists(pouIds, (id) => this.pou.exists(id));
			const typeExists = this.cachedExists(typeIds, (id) =>
				this.type.exists(id),
			);
			const entityExists = (id: string) => pouExists(id) || typeExists(id);
			for (const variable of variables) {
				if (!pouExists(variable.pou_id)) {
					skipped.skippedVars++;
					continue;
				}
				this.variable.insertVariable(variable);
			}
			for (const field of fields) {
				if (!typeExists(field.parent_type_id)) {
					skipped.skippedFields++;
					continue;
				}
				this.field.insert(field);
			}
			for (const relationship of relationships) {
				if (this.symbolicReference.getFileById(relationship.id) !== undefined) {
					throw new Error(
						`Relationship ID belongs to another symbolic reference: ${relationship.id}`,
					);
				}
				if (
					!entityExists(relationship.from_id) ||
					!entityExists(relationship.to_id)
				) {
					skipped.skippedRels++;
					continue;
				}
				this.relationship.insert(relationship);
			}
			for (const reference of references) {
				const existingOwner = this.relationship.getFileById(reference.id);
				if (existingOwner !== undefined && existingOwner !== filePath) {
					throw new Error(
						`Symbolic reference ID belongs to another file: ${reference.id}`,
					);
				}
				if (
					!pouIds.has(reference.from_id) &&
					!typeIds.has(reference.from_id) &&
					entityExists(reference.from_id)
				) {
					throw new Error(
						`Symbolic reference source belongs to another file: ${reference.from_id}`,
					);
				}
				if (!entityExists(reference.from_id)) {
					skipped.skippedRels++;
					continue;
				}
				this.symbolicReference.insert(reference);
			}
			this.resolveReferences(filePath, changedNames, entityExists);
			this.file.insertOrUpdate({
				path: filePath,
				hash,
				last_indexed: Date.now(),
				pou_count: pous.length,
				var_count: variables.length - skipped.skippedVars,
				index_version: INDEX_FORMAT_VERSION,
			});
		});
		return skipped;
	}

	deleteFileData(filePath: string): {
		removedEntities: number;
		removedRelationships: number;
		removedFiles: string[];
	} {
		return this.transaction(() => {
			const pous = this.pou.getIdentitiesByFile(filePath);
			const types = this.type.getIdentitiesByFile(filePath);
			const changedNames = new Set(
				[...pous, ...types].map((entity) => entity.name.toLowerCase()),
			);
			const deletedFileKey = referenceFileKey(filePath);
			const pinnedCallers = new Set(
				this.symbolicReference
					.getByTargetFile(filePath)
					.filter(
						(reference) =>
							reference.target_file &&
							referenceFileKey(reference.target_file) === deletedFileKey &&
							referenceFileKey(reference.file_path) !== deletedFileKey,
					)
					.map((reference) => reference.file_path),
			);
			for (const callerFile of pinnedCallers) this.file.markDirty(callerFile);
			const variables = this.db.raw
				.query<{ count: number }, [string]>(`
				SELECT COUNT(*) AS count FROM st_variables
				WHERE pou_id IN (SELECT id FROM st_pous WHERE file_path = ?)
			`)
				.get(filePath)!.count;
			const relationships = this.db.raw
				.query<{ count: number }, [string, string, string, string, string]>(`
				SELECT COUNT(*) AS count FROM st_relationships
				WHERE file_path = ?
					OR from_id IN (SELECT id FROM st_pous WHERE file_path = ?)
					OR to_id IN (SELECT id FROM st_pous WHERE file_path = ?)
					OR from_id IN (SELECT id FROM st_types WHERE file_path = ?)
					OR to_id IN (SELECT id FROM st_types WHERE file_path = ?)
			`)
				.get(filePath, filePath, filePath, filePath, filePath)!.count;
			const hadFile = this.file.getByPath(filePath) !== undefined;
			this.relationship.deleteByFile(filePath);
			this.symbolicReference.deleteByFile(filePath);
			this.variable.deleteByFile(filePath);
			this.variable.deleteListsByFile(filePath);
			this.field.deleteByFile(filePath);
			this.pou.deleteByFile(filePath);
			this.type.deleteByFile(filePath);
			this.diagnostic.deleteByFile(filePath);
			this.file.delete(filePath);
			this.resolveReferences(
				filePath,
				new Set([...pous, ...types].map((entity) => entity.name.toLowerCase())),
				(id) => this.pou.exists(id) || this.type.exists(id),
			);
			return {
				removedEntities: pous.length + types.length + variables,
				removedRelationships: relationships,
				removedFiles: hadFile ? [filePath] : [],
			};
		});
	}

	private collectChangedNames(
		previous: { id: string; name: string }[],
		next: { id: string; name: string }[],
		names: Set<string>,
	): void {
		const oldNames = new Map(
			previous.map((entity) => [entity.id, entity.name.toLowerCase()]),
		);
		for (const entity of next) {
			const name = entity.name.toLowerCase();
			const oldName = oldNames.get(entity.id);
			if (oldName !== name) {
				names.add(name);
				if (oldName !== undefined) names.add(oldName);
			}
			oldNames.delete(entity.id);
		}
		for (const name of oldNames.values()) names.add(name);
	}

	private cachedExists(
		knownIds: Set<string>,
		lookup: (id: string) => boolean,
	): (id: string) => boolean {
		const cached = new Map<string, boolean>();
		return (id) => {
			if (knownIds.has(id)) return true;
			const existing = cached.get(id);
			if (existing !== undefined) return existing;
			const found = lookup(id);
			cached.set(id, found);
			return found;
		};
	}

	private resolveReferences(
		filePath: string,
		changedNames: Set<string>,
		entityExists: (id: string) => boolean,
	): void {
		const references = this.symbolicReference.getAffected(
			filePath,
			changedNames,
		);
		const targets = this.symbolicReference.resolveTargets(references);
		for (const reference of references) {
			if (!entityExists(reference.from_id)) {
				this.relationship.deleteById(reference.id);
				this.symbolicReference.deleteById(reference.id);
				continue;
			}
			const toId = targets.get(reference.id);
			if (!toId) {
				this.relationship.deleteById(reference.id);
				continue;
			}
			this.relationship.upsert({
				id: reference.id,
				from_id: reference.from_id,
				to_id: toId,
				type: reference.type,
				file_path: reference.file_path,
				line: reference.line,
				metadata: reference.metadata,
			});
		}
	}
}
