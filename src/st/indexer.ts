/**
 * ST Indexer Service (SQLite-backed)
 *
 * Orchestrates the full pipeline:
 * SCAN → STRIP → LSP → EXTRACT → BUILD → STORE (SQLite)
 *
 * All data persists in SQLite tables (st_pous, st_variables, st_types, st_relationships, st_files).
 * CALLS edges are built via regex parsing of function calls.
 * Variable directions (VAR_INPUT, VAR_OUTPUT, etc.) are extracted from source code.
 * EXTENDS/IMPLEMENTS clauses are extracted from FB declarations.
 */

import { pathToFileURL } from "node:url";
import { readdirSync } from "fs";
import { join, relative, resolve } from "path";
import { LSPClient } from "../lsp/index.js";
import type { IndexerHooks } from "../telemetry/domain/ports.js";
import { noopHooks } from "../telemetry/domain/ports.js";
import type { ProgressReporter } from "../types/progress.js";
import { maskNonCode } from "./comment-stripper.js";
import {
	buildEdgesStage,
	cleanupStage,
	collectCallReferences,
	collectDiagnostics,
	extractStage,
	lspOpenStage,
	type PrepareResult,
	parseStage,
	persistStage,
	prepareStage,
	readSourceSnapshot,
	resolveStage,
} from "./pipeline";
import {
	INDEX_FORMAT_VERSION,
	type STPOU,
	STSQLiteManager,
	type STSymbolicReference,
	type STVariable,
} from "./sqlite-manager";

// === ST Source Code Parsers ===

/**
 * Extract variable direction from a VAR section header.
 * Maps: VAR_INPUT → 'VAR_INPUT', VAR_OUTPUT → 'VAR_OUTPUT', etc.
 */
function varSectionToDirection(header: string): string {
	const upper = header.toUpperCase().trim();
	if (upper.startsWith("VAR_INPUT")) return "VAR_INPUT";
	if (upper.startsWith("VAR_OUTPUT")) return "VAR_OUTPUT";
	if (upper.startsWith("VAR_IN_OUT")) return "VAR_IN_OUT";
	if (upper.startsWith("VAR_TEMP")) return "VAR_TEMP";
	if (upper.startsWith("VAR_GLOBAL")) return "VAR_GLOBAL";
	if (upper.startsWith("VAR_EXTERNAL")) return "VAR_EXTERNAL";
	if (upper.startsWith("VAR_CONSTANT")) return "VAR_CONSTANT";
	if (upper.startsWith("VAR")) return "VAR";
	return "VAR";
}

/**
 * Parse variable declarations from a VAR section.
 * Returns array of { name, varType, line } objects.
 * Handles: varName : TypeName; varName1, varName2 : TypeName;
 */
function parseVarSection(
	content: string,
	startLine: number,
): { name: string; varType: string; line: number }[] {
	const variables: { name: string; varType: string; line: number }[] = [];
	const lines = content.split("\n");

	for (let i = 0; i < lines.length; i++) {
		const line = lines[i].trim();
		// Skip empty lines, comments, END_VAR
		if (
			!line ||
			line.startsWith("//") ||
			line.startsWith("(*") ||
			line.toUpperCase() === "END_VAR"
		)
			continue;

		// Match: varName : Type or varName1, varName2 : Type
		// Also handles: varName AT %IX0.0 : Type (direct variables)
		const varMatch = line.match(
			/^([A-Za-z_][A-Za-z0-9_]*(?:\s*,\s*[A-Za-z_][A-Za-z0-9_]*)*)\s*(?:AT\s+\S+\s*)?:\s*(.+?);?$/,
		);
		if (varMatch) {
			const names = varMatch[1].split(",").map((n) => n.trim());
			const varType = varMatch[2].split(":=", 1)[0].replace(/;$/, "").trim();
			for (const name of names) {
				if (name && !name.startsWith("//")) {
					variables.push({ name, varType, line: startLine + i + 1 });
				}
			}
		}
	}

	return variables;
}

/**
 * Extract all variables with directions from ST source code.
 * Returns map: pouName → { direction, variables[] }
 */
export function extractVariablesWithDirections(content: string): Map<
	string,
	{
		direction: string;
		variables: { name: string; varType: string; line: number }[];
	}[]
> {
	const result = new Map<
		string,
		{
			direction: string;
			variables: { name: string; varType: string; line: number }[];
		}[]
	>();
	const lines = maskNonCode(content).split("\n");

	// Track current POU context
	let currentPouName: string | null = null;
	let pouVars: {
		direction: string;
		variables: { name: string; varType: string; line: number }[];
	}[] = [];

	for (let i = 0; i < lines.length; i++) {
		const line = lines[i].trim();
		const upper = line.toUpperCase();

		// Detect POU start: FUNCTION_BLOCK name, PROGRAM name, FUNCTION name, METHOD name
		const pouMatch = line.match(
			/^(?:FUNCTION_BLOCK|PROGRAM|FUNCTION|METHOD)\s+([A-Za-z_][A-Za-z0-9_]*)/i,
		);
		if (pouMatch) {
			// Save previous POU
			if (currentPouName) {
				result.set(currentPouName, pouVars);
			}
			currentPouName = pouMatch[1];
			pouVars = [];
			continue;
		}

		// Detect VAR section start
		const varMatch = line.match(
			/^(VAR_INPUT|VAR_OUTPUT|VAR_IN_OUT|VAR_TEMP|VAR_GLOBAL|VAR_EXTERNAL|VAR_CONSTANT|VAR)\b/i,
		);
		if (varMatch && currentPouName) {
			const direction = varSectionToDirection(varMatch[1]);
			// Find END_VAR
			let endLine = i + 1;
			for (let j = i + 1; j < lines.length; j++) {
				if (lines[j].trim().toUpperCase() === "END_VAR") {
					endLine = j;
					break;
				}
			}
			const sectionContent = lines.slice(i + 1, endLine).join("\n");
			const variables = parseVarSection(sectionContent, i + 1);
			if (variables.length > 0) {
				pouVars.push({ direction, variables });
			}
			continue;
		}

		// Detect POU end
		if (
			upper.startsWith("END_FUNCTION_BLOCK") ||
			upper.startsWith("END_PROGRAM") ||
			upper.startsWith("END_FUNCTION") ||
			upper.startsWith("END_METHOD")
		) {
			if (currentPouName) {
				result.set(currentPouName, pouVars);
				currentPouName = null;
				pouVars = [];
			}
		}
	}

	// Save last POU if file doesn't end with END_*
	if (currentPouName) {
		result.set(currentPouName, pouVars);
	}

	return result;
}

/**
 * Extract EXTENDS and IMPLEMENTS clauses from FB declarations.
 * Handles multiline: FUNCTION_BLOCK name EXTENDS Base \n IMPLEMENTS Ifc1, Ifc2
 * Returns map: pouName → { extends?: string, implements?: string[] }
 */
export function extractExtendsImplements(
	content: string,
): Map<string, { extends?: string; implements?: string[] }> {
	const result = new Map<string, { extends?: string; implements?: string[] }>();

	// Strip comments first to avoid false matches from commented code
	const cleanContent = maskNonCode(content);

	// Use multiline approach: match declaration header that may span multiple lines
	// Pattern: FUNCTION_BLOCK/PROGRAM/CLASS name [EXTENDS base] [IMPLEMENTS ifaces]
	// The declaration can span lines, so we join consecutive lines and search

	// First pass: find all FUNCTION_BLOCK/PROGRAM/CLASS declarations with EXTENDS/IMPLEMENTS
	// We use a multiline regex that allows \n between keywords
	const declRegex =
		/^\s*(?:FUNCTION_BLOCK|PROGRAM|CLASS)\s+([A-Za-z_][A-Za-z0-9_]*)(?:\s+EXTENDS\s+([A-Za-z_][A-Za-z0-9_.]*))?(?:\s+IMPLEMENTS\s+([A-Za-z_][A-Za-z0-9_]*(?:\s*,\s*[A-Za-z_][A-Za-z0-9_]*)*))?/gim;

	// To handle multiline declarations, we normalize: collapse whitespace including newlines
	// between declaration keywords into single spaces
	for (const match of cleanContent.matchAll(declRegex)) {
		const pouName = match[1];
		const extendsType = match[2];
		const implementsList = match[3];

		const entry: { extends?: string; implements?: string[] } = {};

		if (extendsType) {
			entry.extends = extendsType.trim();
		}

		if (implementsList) {
			entry.implements = implementsList
				.split(",")
				.map((s) => s.trim())
				.filter((s) => s);
		}

		if (entry.extends || entry.implements) {
			result.set(pouName, entry);
		}
	}

	return result;
}

/**
 * Extract end lines for POU declarations.
 * Masks comments and strings to avoid treating their text as POU declarations.
 * Returns map: pouName → endLine
 */
export function extractPOUEndLines(content: string): Map<string, number> {
	const result = new Map<string, number>();
	const stack: Array<{ name: string; kind: string }> = [];
	const lines = maskNonCode(content).split("\n");
	for (let i = 0; i < lines.length; i++) {
		const declaration = lines[i]
			.trim()
			.match(
				/^(FUNCTION_BLOCK|PROGRAM|FUNCTION|METHOD|CLASS)\s+([A-Za-z_][A-Za-z0-9_]*)/i,
			);
		if (declaration)
			stack.push({ name: declaration[2], kind: declaration[1].toUpperCase() });
		const ending = lines[i]
			.trim()
			.match(/^END_(FUNCTION_BLOCK|PROGRAM|FUNCTION|METHOD|CLASS)\b/i);
		if (ending && stack.at(-1)?.kind === ending[1].toUpperCase()) {
			result.set(stack.pop()!.name, i + 1);
		}
	}
	return result;
}

export interface IndexStats {
	totalFiles: number;
	indexedFiles: number;
	skippedFiles: number;
	totalEntities: number;
	totalEdges: number;
	totalTime: number;
	errors: number;
	failedFiles: Array<{ file: string; error: string }>;
	removedFiles: string[];
	aborted: boolean;
}

export interface IndexProgress {
	totalFiles: number;
	processedFiles: number;
	currentFile: string;
	indexedFiles: number;
	skippedFiles: number;
	errors: number;
}

export interface IndexOptions {
	incremental?: boolean;
	forceReindex?: boolean;
	reset?: boolean;
	excludePatterns?: string[];
	signal?: AbortSignal;
	maxFilesPerBatch?: number;
	reporter?: ProgressReporter;
	onStarted?: (files: readonly string[]) => void;
	onProgress?: (progress: IndexProgress) => void;
}

export interface FileRecord {
	path: string;
	hash: string;
	lastIndexed: number;
	entityCount: number;
}

export { extractCalls } from "./call-extractor.js";

export class STIndexer {
	private lspClient: LSPClient | null = null;
	private sqliteManager: STSQLiteManager | null = null;
	private mutationTail: Promise<void> = Promise.resolve();
	private stopPromise: Promise<void> | null = null;
	private closing = false;
	private databaseInitialized: boolean;
	public readonly hooks: IndexerHooks;

	constructor(
		private lspPath: string,
		public workspaceDir: string,
		sqliteDbPath?: string,
		hooks?: IndexerHooks,
		sqliteManager?: STSQLiteManager,
	) {
		this.workspaceDir = resolve(workspaceDir);
		const defaultDbPath = join(
			this.workspaceDir,
			".code-graph-rag",
			"st-graph.db",
		);
		this.sqliteManager =
			sqliteManager ?? new STSQLiteManager(sqliteDbPath || defaultDbPath);
		this.databaseInitialized = sqliteManager !== undefined;
		this.hooks = hooks ?? noopHooks;
	}

	private enqueue<T>(
		operation: () => T | Promise<T>,
		allowClosing = false,
	): Promise<T> {
		if (this.closing && !allowClosing) {
			return Promise.reject(new Error("Indexer is stopping or stopped"));
		}
		const result = this.mutationTail.then(operation);
		this.mutationTail = result.then(
			() => {},
			() => {},
		);
		return result;
	}

	async start(): Promise<void> {
		return this.enqueue(() => {
			if (!this.sqliteManager) throw new Error("Indexer is stopped");
			if (!this.databaseInitialized) {
				this.sqliteManager.initialize();
				this.databaseInitialized = true;
			}
		});
	}

	private async startLsp(): Promise<void> {
		if (this.lspClient?.isRunning()) return;
		if (this.lspClient) {
			await this.lspClient.stop();
			this.lspClient = null;
		}
		const client = new LSPClient(this.lspPath);
		try {
			await client.start();
			await client.initialize(pathToFileURL(this.workspaceDir).href);
			client.sendNotification("initialized", {});
			this.lspClient = client;
		} catch (error) {
			await client.stop();
			throw error;
		}
	}

	async stop(): Promise<void> {
		if (this.stopPromise) return this.stopPromise;
		this.closing = true;
		this.stopPromise = this.enqueue(async () => {
			try {
				await this.lspClient?.stop();
			} finally {
				this.lspClient = null;
				this.sqliteManager?.close();
				this.sqliteManager = null;
			}
		}, true);
		return this.stopPromise;
	}

	scanFiles(
		excludePatterns = [
			"node_modules",
			".git",
			".vscode",
			".code-graph-rag",
			"dist",
			"build",
			"bin",
			"obj",
		],
	): string[] {
		const files: string[] = [];
		const patterns = excludePatterns.map(
			(pattern) =>
				new RegExp(
					"(^|/)" +
						pattern
							.replace(/\\/g, "/")
							.split("*")
							.map((part) => part.replace(/[.*+?^${}()|[\]\\]/g, "\\$&"))
							.join(".*") +
						"($|/)",
					"i",
				),
		);
		const excluded = (path: string) =>
			patterns.some((pattern) => pattern.test(path.replace(/\\/g, "/")));
		const walk = (dir: string) => {
			for (const entry of readdirSync(dir, { withFileTypes: true })) {
				const fullPath = join(dir, entry.name);
				const relativePath = relative(this.workspaceDir, fullPath);
				if (excluded(relativePath)) continue;
				if (entry.isDirectory()) walk(fullPath);
				else if (entry.isFile() && /\.(st|pou)$/i.test(entry.name))
					files.push(fullPath);
			}
		};
		walk(this.workspaceDir);
		files.sort((a, b) => {
			const aName = relative(this.workspaceDir, a);
			const bName = relative(this.workspaceDir, b);
			const common =
				Number(bName.startsWith("_common")) -
				Number(aName.startsWith("_common"));
			return common || aName.localeCompare(bName);
		});
		return files;
	}

	needsIndexing(filePath: string, hash?: string): boolean {
		const normalizedPath = resolve(this.workspaceDir, filePath);
		const record = this.sqliteManager?.getFileByPath(normalizedPath);
		if (!record || record.index_version !== INDEX_FORMAT_VERSION) return true;
		try {
			return (hash ?? readSourceSnapshot(normalizedPath).hash) !== record.hash;
		} catch {
			return true;
		}
	}

	resetGraph(): Promise<{
		deletedEntities: number;
		deletedRelationships: number;
	}> {
		return this.enqueue(() => this.resetGraphUnlocked());
	}

	private async resetGraphUnlocked(): Promise<{
		deletedEntities: number;
		deletedRelationships: number;
	}> {
		if (!this.sqliteManager) throw new Error("Indexer not started");
		const client = this.lspClient;
		this.lspClient = null;
		await client?.stop();
		return this.sqliteManager.resetGraph();
	}

	private async retireLspAfterRemovals(
		files: readonly string[],
	): Promise<void> {
		if (files.length === 0) return;
		// Trust LSP can retain a deleted semantic source when canonicalizing its
		// now-missing path produces a different key (for example a Windows alias).
		// A fresh workspace index must precede the next caller's semantic queries.
		const client = this.lspClient;
		this.lspClient = null;
		await client?.stop();
	}

	/**
	 * Index a single file and store in SQLite.
	 * Phase 6: Refactored to 8-stage pipeline.
	 * C1 fix: try/finally ensures closeDocument is always called.
	 */
	async indexFile(
		filePath: string,
		fileIndex?: number,
		totalFiles?: number,
		reporter?: ProgressReporter,
	): Promise<{ entityCount: number; edgeCount: number }> {
		return this.enqueue(async () => {
			const path = resolve(this.workspaceDir, filePath);
			const snapshot = readSourceSnapshot(path);
			if (!this.needsIndexing(path, snapshot.hash)) {
				return { entityCount: 0, edgeCount: 0 };
			}
			try {
				return await this.indexPreparedFile(
					prepareStage(path, this.workspaceDir, snapshot),
					fileIndex,
					totalFiles,
					reporter,
				);
			} catch (error) {
				this.sqliteManager?.markFileDirty(path);
				throw error;
			}
		});
	}

	protected async indexPreparedFile(
		prepared: PrepareResult,
		fileIndex?: number,
		totalFiles?: number,
		reporter?: ProgressReporter,
	): Promise<{ entityCount: number; edgeCount: number }> {
		if (!this.sqliteManager || !this.databaseInitialized) {
			throw new Error("Indexer not started");
		}
		await this.startLsp();
		const lspClient = this.lspClient!;
		const filePath = prepared.filePath;

		const stageEmit = (
			stage:
				| "preparing"
				| "lsp_open"
				| "parsing"
				| "extracting"
				| "building_edges"
				| "resolving"
				| "persisting"
				| "cleanup"
				| "done",
		): void => {
			if (fileIndex === undefined || totalFiles === undefined) return;
			const rel = relative(this.workspaceDir, filePath);
			this.hooks.onLspProgress({
				file: rel,
				current: fileIndex + 1,
				total: totalFiles,
				stage,
			});
		};

		// Stage 1: Prepare
		stageEmit("preparing");

		// Progress
		if (fileIndex !== undefined && totalFiles !== undefined) {
			reporter?.report({
				current: fileIndex + 1,
				total: totalFiles,
				file: prepared.relativePath,
				status: "indexing",
			});
		}

		// Stage 2: LSP Open
		stageEmit("lsp_open");

		try {
			const opened = await lspOpenStage(
				lspClient,
				prepared.uri,
				prepared.originalContent,
			);
			// Stage 3: Parse
			stageEmit("parsing");
			const { entities } = await parseStage(
				lspClient,
				prepared.uri,
				filePath,
				prepared.comments,
				opened.symbols,
			);

			// Stage 4: Extract
			stageEmit("extracting");
			const extracted = extractStage(prepared.originalContent);

			// Stage 5: Build Edges
			stageEmit("building_edges");
			const { structuralEdges } = buildEdgesStage(entities);

			// Stage 6: Resolve
			stageEmit("resolving");
			const resolved = resolveStage(
				entities,
				structuralEdges,
				extracted.varsByScope,
				extracted.extendsImplements,
				extracted.pouEndLines,
				filePath,
				this.sqliteManager,
			);

			// Extract CALLS edges via LSP (still private method on indexer)
			const callRelationships = await this.extractCallsLSP(
				prepared.uri,
				prepared.originalContent,
				resolved.pous,
				filePath,
				resolved.variables,
			);
			resolved.references.push(...callRelationships);

			// Stage 7: Persist
			stageEmit("persisting");
			const diagnostics = await collectDiagnostics(
				lspClient,
				prepared.uri,
				filePath,
			);
			const persistResult = persistStage(
				{
					filePath,
					hash: prepared.hash,
					pous: resolved.pous,
					variables: resolved.variables,
					types: resolved.types,
					relationships: resolved.relationships,
					references: resolved.references,
					diagnostics,
				},
				this.sqliteManager,
			);

			// Diagnostics
			const diags = lspClient.getDiagnostics(prepared.uri);
			if (diags && diags.length > 0) {
				const rel = relative(this.workspaceDir, filePath);
				for (const d of diags) {
					this.hooks.onLspDiagnostic({
						file: rel,
						line: d.range.start.line + 1,
						severity: severityToString(d.severity),
						message: d.message,
					});
				}
			}

			// Progress done
			if (fileIndex !== undefined && totalFiles !== undefined) {
				stageEmit("done");
				reporter?.report({
					current: fileIndex + 1,
					total: totalFiles,
					file: prepared.relativePath,
					status: "done",
					entities: persistResult.entityCount,
					edges: persistResult.edgeCount,
				});
			}

			return persistResult;
		} finally {
			// Stage 8: Cleanup (always, even on error)
			stageEmit("cleanup");
			await cleanupStage(lspClient, prepared.uri);
		}
	}

	indexAll(options: IndexOptions = {}): Promise<IndexStats> {
		const config = { ...options };
		return this.enqueue(() =>
			this.runIndex(this.scanFiles(config.excludePatterns), config),
		);
	}

	indexFiles(
		filePaths: string[],
		options: IndexOptions = {},
	): Promise<IndexStats> {
		const files = [...filePaths];
		const config = { ...options };
		return this.enqueue(() => this.runIndex(files, config));
	}

	private async runIndex(
		filePaths: readonly string[],
		options: IndexOptions,
	): Promise<IndexStats> {
		const manager = this.sqliteManager;
		if (!manager || !this.databaseInitialized)
			throw new Error("Indexer not started");
		const startTime = Date.now();
		const files = [
			...new Set(filePaths.map((file) => resolve(this.workspaceDir, file))),
		];
		const maxFilesPerBatch = options.maxFilesPerBatch ?? 25;
		if (!Number.isInteger(maxFilesPerBatch) || maxFilesPerBatch < 1) {
			throw new Error("maxFilesPerBatch must be a positive integer");
		}
		const stats: IndexStats = {
			totalFiles: files.length,
			indexedFiles: 0,
			skippedFiles: 0,
			totalEntities: 0,
			totalEdges: 0,
			totalTime: 0,
			errors: 0,
			failedFiles: [],
			removedFiles: [],
			aborted: false,
		};
		options.onStarted?.(files);
		this.hooks.onIndexStarted({
			workspace: this.workspaceDir,
			totalFiles: files.length,
		});
		const progress = (processedFiles: number, currentFile: string) =>
			options.onProgress?.({
				totalFiles: files.length,
				processedFiles,
				currentFile,
				indexedFiles: stats.indexedFiles,
				skippedFiles: stats.skippedFiles,
				errors: stats.errors,
			});
		progress(0, "");
		if (options.signal?.aborted) stats.aborted = true;
		if (options.reset && !stats.aborted) await this.resetGraphUnlocked();
		if (!stats.aborted && !options.reset) {
			stats.removedFiles = manager.cleanStaleEntries().removedFiles;
			await this.retireLspAfterRemovals(stats.removedFiles);
		}
		const force =
			options.forceReindex || options.incremental === false || options.reset;
		let processed = 0;
		for (let i = 0; i < files.length && !stats.aborted; i++) {
			if (options.signal?.aborted) {
				stats.aborted = true;
				break;
			}
			const file = files[i];
			const relativePath = relative(this.workspaceDir, file);
			const fileStart = Date.now();
			progress(i, relativePath);
			try {
				const snapshot = readSourceSnapshot(file);
				if (!force && !this.needsIndexing(file, snapshot.hash)) {
					stats.skippedFiles++;
					options.reporter?.report({
						current: i + 1,
						total: files.length,
						file: relativePath,
						status: "done",
						entities: 0,
						edges: 0,
					});
				} else {
					this.hooks.onIndexFileStarted({
						file: relativePath,
						index: i + 1,
						total: files.length,
					});
					const result = await this.indexPreparedFile(
						prepareStage(file, this.workspaceDir, snapshot),
						i,
						files.length,
						options.reporter,
					);
					stats.indexedFiles++;
					stats.totalEntities += result.entityCount;
					stats.totalEdges += result.edgeCount;
					this.hooks.onIndexFileDone({
						file: relativePath,
						index: i + 1,
						total: files.length,
						entities: result.entityCount,
						edges: result.edgeCount,
						durationMs: Date.now() - fileStart,
					});
				}
			} catch (error) {
				const message = error instanceof Error ? error.message : String(error);
				manager.markFileDirty(file);
				stats.errors++;
				stats.failedFiles.push({ file: relativePath, error: message });
				this.hooks.onIndexFileFailed({
					file: relativePath,
					index: i + 1,
					total: files.length,
					error: message,
				});
				options.reporter?.report({
					current: i + 1,
					total: files.length,
					file: relativePath,
					status: "error",
					errorMessage: message,
				});
				console.error(`[ST Index] FAILED ${relativePath}: ${message}`);
			}
			processed = i + 1;
			progress(processed, relativePath);
			if (processed % maxFilesPerBatch === 0 && processed < files.length) {
				await new Promise<void>((done) => setTimeout(done, 0));
			}
		}
		stats.aborted ||= options.signal?.aborted === true;
		if (!stats.aborted && (stats.indexedFiles > 0 || stats.errors > 0)) {
			const removedAfterIndex = manager.cleanStaleEntries().removedFiles;
			await this.retireLspAfterRemovals(removedAfterIndex);
			stats.removedFiles = [
				...new Set([...stats.removedFiles, ...removedAfterIndex]),
			];
		}
		stats.totalTime = Date.now() - startTime;
		progress(processed, "");
		if (!stats.aborted) {
			this.hooks.onIndexDone({
				workspace: this.workspaceDir,
				indexedFiles: stats.indexedFiles,
				skippedFiles: stats.skippedFiles,
				totalEntities: stats.totalEntities,
				totalEdges: stats.totalEdges,
				totalTimeMs: stats.totalTime,
			});
		}
		this.emitSqliteStats();
		return stats;
	}

	/**
	 * Emit current SQLite graph stats. Safe to call when manager is null.
	 */
	private emitSqliteStats(): void {
		const mgr = this.sqliteManager;
		if (!mgr) return;
		try {
			const health = mgr.getGraphHealth();
			this.hooks.onSqliteStats({
				pous: health.entities.total,
				variables: 0, // not exposed via getGraphHealth; dashboard can derive
				types: 0,
				relationships: health.edges.total,
				files: health.files.total,
				dbBytes: 0,
			});
		} catch {
			// never let telemetry crash the indexer
		}
	}

	/**
	 * Get SQLite manager for direct queries.
	 */
	getSQLiteManager(): STSQLiteManager | null {
		return this.sqliteManager;
	}

	/**
	 * Extract CALLS edges using LSP callHierarchy.
	 * For each POU in the file, calls outgoingCalls to get precise callee targets.
	 * Falls back to regex extractCalls() if LSP returns empty.
	 */
	private async extractCallsLSP(
		uri: string,
		content: string,
		pous: STPOU[],
		filePath: string,
		variables: STVariable[],
	): Promise<STSymbolicReference[]> {
		if (!this.lspClient) return [];
		return collectCallReferences(
			this.lspClient,
			uri,
			content,
			pous,
			variables,
			filePath,
		);
	}
}

/**
 * LSP severity values per the spec:
 *   1 = Error, 2 = Warning, 3 = Information, 4 = Hint
 * Defensive: anything else → "info".
 */
function severityToString(
	s: number | undefined,
): "error" | "warning" | "info" | "hint" {
	switch (s) {
		case 1:
			return "error";
		case 2:
			return "warning";
		case 3:
			return "info";
		case 4:
			return "hint";
		default:
			return "info";
	}
}
