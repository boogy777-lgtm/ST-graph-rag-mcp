import type { Statement } from "bun:sqlite";
import { posix, win32 } from "node:path";
import type { STSymbolicReference } from "../st/index.js";
import type { IDatabase } from "./interfaces";

export function referenceFileKey(
	filePath: string,
	platform: NodeJS.Platform = process.platform,
): string {
	return platform === "win32"
		? win32.normalize(filePath).toLowerCase()
		: posix.normalize(filePath);
}

type DefinitionCandidate = {
	id: string;
	file_path: string;
	kind: "pou" | "type";
};

export class SymbolicReferenceRepository {
	private readonly insertStmt: Statement;
	private readonly deleteByFileStmt: Statement;
	private readonly deleteByIdStmt: Statement;
	private readonly getByFileStmt: Statement;
	private readonly getByNameStmt: Statement;
	private readonly findPousStmt: Statement;
	private readonly findTypesStmt: Statement;
	private readonly getFileByIdStmt: Statement;
	private readonly getByTargetFileStmt: Statement;

	constructor(db: IDatabase) {
		this.insertStmt = db.raw.query(`
			INSERT INTO st_symbolic_references
				(id, from_id, target_name, target_kind, target_file, type, file_path, line, metadata)
			VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)
		`);
		this.deleteByFileStmt = db.raw.query(
			`DELETE FROM st_symbolic_references WHERE file_path = ?`,
		);
		this.deleteByIdStmt = db.raw.query(
			`DELETE FROM st_symbolic_references WHERE id = ?`,
		);
		this.getByFileStmt = db.raw.query(
			`SELECT * FROM st_symbolic_references WHERE file_path = ?`,
		);
		this.getByNameStmt = db.raw.query(
			`SELECT * FROM st_symbolic_references WHERE target_name = ? COLLATE NOCASE`,
		);
		this.getFileByIdStmt = db.raw.query(
			`SELECT file_path FROM st_symbolic_references WHERE id = ?`,
		);
		this.getByTargetFileStmt = db.raw.query(
			`SELECT * FROM st_symbolic_references WHERE target_file = ?`,
		);
		this.findPousStmt = db.raw.query(
			`SELECT id, file_path, 'pou' AS kind FROM st_pous WHERE name = ? COLLATE NOCASE`,
		);
		this.findTypesStmt = db.raw.query(
			`SELECT id, file_path, 'type' AS kind FROM st_types WHERE name = ? COLLATE NOCASE`,
		);
	}

	insert(reference: STSymbolicReference): void {
		this.insertStmt.run(
			reference.id,
			reference.from_id,
			reference.target_name,
			reference.target_kind,
			reference.target_file ? referenceFileKey(reference.target_file) : null,
			reference.type,
			reference.file_path,
			reference.line ?? null,
			reference.metadata ?? null,
		);
	}

	deleteByFile(filePath: string): void {
		this.deleteByFileStmt.run(filePath);
	}

	deleteById(id: string): void {
		this.deleteByIdStmt.run(id);
	}

	getFileById(id: string): string | undefined {
		const row = this.getFileByIdStmt.get(id) as { file_path: string } | null;
		return row?.file_path;
	}

	getByTargetFile(filePath: string): STSymbolicReference[] {
		return this.getByTargetFileStmt.all(
			referenceFileKey(filePath),
		) as STSymbolicReference[];
	}

	getByFile(filePath: string): STSymbolicReference[] {
		return this.getByFileStmt.all(filePath) as STSymbolicReference[];
	}

	getAffected(
		filePath: string,
		targetNames: Set<string>,
	): STSymbolicReference[] {
		const references = new Map(
			this.getByFile(filePath).map((reference) => [reference.id, reference]),
		);
		for (const name of targetNames) {
			for (const reference of this.getByNameStmt.all(
				name,
			) as STSymbolicReference[]) {
				references.set(reference.id, reference);
			}
		}
		return [...references.values()];
	}

	resolveTargets(
		references: STSymbolicReference[],
	): Map<string, string | undefined> {
		const candidatesByName = new Map<string, DefinitionCandidate[]>();
		const targets = new Map<string, string | undefined>();
		for (const reference of references) {
			const name = reference.target_name.toLowerCase();
			let allCandidates = candidatesByName.get(name);
			if (!allCandidates) {
				allCandidates = [
					...(this.findPousStmt.all(name) as DefinitionCandidate[]),
					...(this.findTypesStmt.all(name) as DefinitionCandidate[]),
				];
				candidatesByName.set(name, allCandidates);
			}
			const targetFile = reference.target_file
				? referenceFileKey(reference.target_file)
				: undefined;
			const sourceFile = referenceFileKey(reference.file_path);
			let candidates = allCandidates.filter(
				(candidate) =>
					(reference.target_kind === "any" ||
						candidate.kind === reference.target_kind) &&
					(!targetFile || referenceFileKey(candidate.file_path) === targetFile),
			);
			if (!reference.target_file) {
				const local = candidates.filter(
					(candidate) => referenceFileKey(candidate.file_path) === sourceFile,
				);
				if (local.length > 0) candidates = local;
			}
			if (
				reference.target_kind === "any" &&
				candidates.some((candidate) => candidate.kind === "pou")
			) {
				candidates = candidates.filter((candidate) => candidate.kind === "pou");
			}
			targets.set(
				reference.id,
				candidates.length === 1 ? candidates[0].id : undefined,
			);
		}
		return targets;
	}
}
