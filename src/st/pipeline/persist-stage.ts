import type {
	STDiagnostic,
	STPOU,
	STRelationship,
	STSQLiteManager,
	STSymbolicReference,
	STType,
	STVariable,
} from "../sqlite-manager";

export interface PersistInput {
	filePath: string;
	hash: string;
	pous: STPOU[];
	variables: STVariable[];
	types: STType[];
	relationships: STRelationship[];
	references?: STSymbolicReference[];
	diagnostics?: STDiagnostic[];
}

export interface PersistResult {
	entityCount: number;
	edgeCount: number;
	skippedRels: number;
}

export function persistStage(
	input: PersistInput,
	sqliteManager: STSQLiteManager,
): PersistResult {
	let skippedRels = 0;
	sqliteManager.transaction(() => {
		const skipped = sqliteManager.bulkInsertFileData(
			input.filePath,
			input.hash,
			input.pous,
			[],
			input.variables,
			input.types,
			input.relationships,
			[],
			input.references,
		);
		if (
			skipped.skippedVars > 0 ||
			skipped.skippedRels > 0 ||
			skipped.skippedFields > 0
		) {
			throw new Error(
				`Invalid file snapshot: ${skipped.skippedVars} variables, ${skipped.skippedRels} relationships, ${skipped.skippedFields} fields rejected`,
			);
		}
		skippedRels = skipped.skippedRels;
		if (input.diagnostics !== undefined)
			sqliteManager.replaceDiagnostics(input.filePath, input.diagnostics);
	});
	return {
		entityCount:
			input.pous.length + input.variables.length + input.types.length,
		edgeCount: sqliteManager.countRelationshipsByFile(input.filePath),
		skippedRels,
	};
}
