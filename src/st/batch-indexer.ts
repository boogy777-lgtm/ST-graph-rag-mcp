import { resolve } from "path";
import type { STIndexer } from "./indexer";

export type BatchStatus =
	| "idle"
	| "running"
	| "completed"
	| "aborted"
	| "error";

export interface BatchProgress {
	totalFiles: number;
	processedFiles: number;
	currentFile: string;
	percent: number;
}

export interface BatchResult {
	indexedFiles: number;
	skippedFiles: number;
	errors: number;
	duration: number;
	failedFiles?: Array<{ file: string; error: string }>;
	removedFiles?: string[];
}

export interface BatchSession {
	sessionId: string;
	status: BatchStatus;
	progress: BatchProgress;
	result?: BatchResult;
	error?: string;
	abortController: AbortController;
	config: BatchIndexConfig;
	startTime: number;
	files: string[];
	currentIndex: number;
}

export interface BatchIndexConfig {
	directory?: string;
	excludePatterns?: string[];
	incremental?: boolean;
	fullScan?: boolean;
	reset?: boolean;
	maxFilesPerBatch?: number;
}

export interface BatchIndexResponse {
	sessionId: string;
	status: BatchStatus;
	progress: BatchProgress;
	result?: BatchResult;
	error?: string;
}

function generateSessionId(): string {
	return `batch-${Date.now().toString(36)}-${Math.random().toString(36).slice(2, 8)}`;
}

export class BatchIndexer {
	private sessions = new Map<string, BatchSession>();
	private jobs = new Map<string, Promise<void>>();

	constructor(
		private workspaceDir: string,
		private indexer: STIndexer,
		private maxFilesPerBatch = 25,
	) {}

	async cleanup(): Promise<void> {
		for (const session of this.sessions.values()) {
			if (this.jobs.has(session.sessionId)) session.abortController.abort();
		}
		await Promise.allSettled(this.jobs.values());
		this.jobs.clear();
		this.sessions.clear();
	}

	async startSession(
		config: BatchIndexConfig & { sessionId?: string },
	): Promise<BatchIndexResponse> {
		const sessionId = config.sessionId || generateSessionId();
		const existing = this.sessions.get(sessionId);
		if (existing && this.jobs.has(sessionId)) {
			return {
				...this.getSessionStatus(sessionId)!,
				error:
					"Session is still active. Wait for its current file to finish before reusing the ID.",
			};
		}
		if (
			config.directory &&
			resolve(config.directory) !== resolve(this.workspaceDir)
		) {
			throw new Error(
				`BatchIndexer workspace mismatch: expected '${this.workspaceDir}', got '${config.directory}'`,
			);
		}
		const maxFilesPerBatch = config.maxFilesPerBatch ?? this.maxFilesPerBatch;
		if (!Number.isInteger(maxFilesPerBatch) || maxFilesPerBatch < 1) {
			throw new Error("maxFilesPerBatch must be a positive integer");
		}
		const session: BatchSession = {
			sessionId,
			status: "running",
			progress: {
				totalFiles: 0,
				processedFiles: 0,
				currentFile: "",
				percent: 0,
			},
			result: { indexedFiles: 0, skippedFiles: 0, errors: 0, duration: 0 },
			abortController: new AbortController(),
			config: { ...config, maxFilesPerBatch },
			startTime: Date.now(),
			files: [],
			currentIndex: 0,
		};
		this.sessions.set(sessionId, session);
		const job = this.processSession(session);
		this.jobs.set(sessionId, job);
		void job.finally(() => this.jobs.delete(sessionId));
		return this.getSessionStatus(sessionId)!;
	}

	getSessionStatus(sessionId: string): BatchIndexResponse | null {
		const session = this.sessions.get(sessionId);
		if (!session) return null;
		return {
			sessionId,
			status: session.status,
			progress: { ...session.progress },
			result: session.result ? { ...session.result } : undefined,
			error: session.error,
		};
	}

	abortSession(sessionId: string): BatchIndexResponse | null {
		const session = this.sessions.get(sessionId);
		if (!session) return null;
		if (this.jobs.has(sessionId)) {
			session.abortController.abort();
			session.status = "aborted";
			session.error =
				"Indexing aborted by user; the active file is allowed to finish.";
			if (session.result)
				session.result.duration = Date.now() - session.startTime;
		}
		return this.getSessionStatus(sessionId);
	}

	listSessions(): BatchIndexResponse[] {
		return [...this.sessions.keys()].map((id) => this.getSessionStatus(id)!);
	}

	cleanupOldSessions(maxAgeMs = 3_600_000): number {
		const now = Date.now();
		let cleaned = 0;
		for (const [id, session] of this.sessions) {
			if (!this.jobs.has(id) && now - session.startTime > maxAgeMs) {
				this.sessions.delete(id);
				cleaned++;
			}
		}
		return cleaned;
	}

	private async processSession(session: BatchSession): Promise<void> {
		try {
			const result = await this.indexer.indexAll({
				incremental: session.config.incremental,
				forceReindex: session.config.fullScan,
				reset: session.config.reset,
				excludePatterns: session.config.excludePatterns,
				maxFilesPerBatch: session.config.maxFilesPerBatch,
				signal: session.abortController.signal,
				onStarted: (files) => {
					session.files = [...files];
					session.progress.totalFiles = files.length;
				},
				onProgress: (progress) => {
					session.currentIndex = progress.processedFiles;
					session.progress = {
						totalFiles: progress.totalFiles,
						processedFiles: progress.processedFiles,
						currentFile: progress.currentFile,
						percent: progress.totalFiles
							? Math.round(
									(progress.processedFiles / progress.totalFiles) * 100,
								)
							: 0,
					};
					session.result = {
						indexedFiles: progress.indexedFiles,
						skippedFiles: progress.skippedFiles,
						errors: progress.errors,
						duration: Date.now() - session.startTime,
					};
				},
			});
			session.result = {
				indexedFiles: result.indexedFiles,
				skippedFiles: result.skippedFiles,
				errors: result.errors,
				failedFiles: result.failedFiles,
				removedFiles: result.removedFiles,
				duration: Date.now() - session.startTime,
			};
			session.progress.currentFile = "";
			if (result.aborted) {
				session.status = "aborted";
				session.error = "Indexing aborted by user";
			} else if (result.errors > 0) {
				session.status = "error";
				session.error = `${result.errors} file(s) could not be indexed`;
				session.progress.percent = 100;
			} else {
				session.status = "completed";
				session.progress.percent = 100;
			}
		} catch (error) {
			session.status = session.abortController.signal.aborted
				? "aborted"
				: "error";
			session.error = error instanceof Error ? error.message : String(error);
			if (session.result) {
				session.result.errors++;
				session.result.duration = Date.now() - session.startTime;
			}
		}
	}
}
