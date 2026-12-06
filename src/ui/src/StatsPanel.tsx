import type { ReactElement } from "react";
import type { IndexRunSummary, SqliteStats, TelemetryEvent } from "./types.js";

interface StatsPanelProps {
	readonly sqlite: SqliteStats | null;
	readonly indexRun?: IndexRunSummary | null;
	readonly lspStage?: string | null;
	readonly totalEvents?: number;
	readonly failedFiles?: number;
}

export function StatsPanel({ sqlite }: StatsPanelProps): ReactElement {
	const metrics = [
		{
			label: "Indexed entities",
			value: sqlite?.pous,
			hint: "Program units and data types",
		},
		{
			label: "Relationships",
			value: sqlite?.relationships,
			hint: "Calls, types and inheritance",
		},
		{
			label: "Indexed files",
			value: sqlite?.files,
			hint: "Source files in the saved graph",
		},
	];
	return (
		<section aria-label="Workspace statistics">
			<dl className="grid grid-cols-1 gap-3 sm:grid-cols-3">
				{metrics.map(({ label, value, hint }) => (
					<div key={label} className="surface min-w-0 p-3 sm:p-5">
						<dt className="text-sm text-fg-muted">{label}</dt>
						<dd className="mt-1 text-2xl font-semibold tabular-nums text-fg sm:mt-2 sm:text-3xl">
							{value === undefined
								? "—"
								: new Intl.NumberFormat().format(value)}
						</dd>
						<dd className="sr-only text-xs leading-relaxed text-fg-muted lg:not-sr-only lg:mt-2">
							{hint}
						</dd>
					</div>
				))}
			</dl>
			<p className="mt-3 text-xs text-fg-muted">
				{sqlite
					? "Latest snapshot of the saved graph."
					: "Statistics appear when the server reports an indexed workspace."}
			</p>
		</section>
	);
}

export function formatBytes(n: number): string {
	if (!Number.isFinite(n) || n < 0) return "—";
	const units = ["B", "KB", "MB", "GB"];
	const exponent =
		n === 0
			? 0
			: Math.min(Math.floor(Math.log(n) / Math.log(1024)), units.length - 1);
	return `${new Intl.NumberFormat(undefined, { maximumFractionDigits: exponent === 0 ? 0 : 1 }).format(n / 1024 ** exponent)} ${units[exponent]}`;
}

function count(value: unknown): number | null {
	return typeof value === "number" && Number.isFinite(value) && value >= 0
		? value
		: null;
}

export function isEventAfter(
	event: Pick<TelemetryEvent, "id" | "ts">,
	marker: Pick<TelemetryEvent, "id" | "ts">,
): boolean {
	return (
		event.ts > marker.ts || (event.ts === marker.ts && event.id > marker.id)
	);
}

export function deriveIndexRun(
	events: readonly TelemetryEvent[],
): IndexRunSummary | null {
	let started: TelemetryEvent | null = null;
	let terminal: TelemetryEvent | null = null;
	let indexed = 0;
	let skipped = 0;
	let entities = 0;
	let edges = 0;
	let failures = 0;
	let total: number | null = null;
	let lastTimestamp = 0;
	let observed = false;

	for (const event of events) {
		if (event.kind === "index_started") {
			started = event;
			terminal = null;
			indexed = 0;
			skipped = 0;
			entities = 0;
			edges = 0;
			failures = 0;
			total = count(event.totalFiles);
			lastTimestamp = event.ts;
			observed = true;
		} else if (
			event.kind === "index_done" ||
			event.kind === "index_completed" ||
			event.kind === "index_failed"
		) {
			terminal = event;
			observed = true;
			indexed = count(event.indexedFiles) ?? indexed;
			skipped = count(event.skippedFiles) ?? skipped;
			entities = count(event.totalEntities) ?? entities;
			edges = count(event.totalEdges) ?? edges;
			failures = Math.max(
				failures,
				count(event.failedFiles) ?? count(event.errors) ?? 0,
			);
			total = count(event.totalFiles) ?? total;
			lastTimestamp = event.ts;
		} else if (
			terminal === null &&
			(event.kind === "index_file_done" || event.kind === "file_indexed")
		) {
			observed = true;
			indexed += 1;
			entities += count(event.entities) ?? 0;
			edges += count(event.edges) ?? 0;
			total = count(event.total) ?? total;
			lastTimestamp = event.ts;
		} else if (terminal === null && event.kind === "index_file_failed") {
			observed = true;
			failures += 1;
			total = count(event.total) ?? total;
			lastTimestamp = event.ts;
		} else if (terminal === null && event.kind === "index_file_started") {
			observed = true;
			total = count(event.total) ?? total;
			lastTimestamp = event.ts;
		}
	}
	if (!observed) return null;
	const totalFiles = total ?? indexed + skipped + failures;
	const incomplete =
		terminal !== null && total !== null && indexed + skipped < totalFiles;
	const failed =
		terminal !== null &&
		(terminal.kind === "index_failed" || failures > 0 || incomplete);
	return {
		workspace:
			typeof started?.workspace === "string"
				? started.workspace
				: typeof terminal?.workspace === "string"
					? terminal.workspace
					: "Workspace not reported",
		totalFiles,
		indexedFiles: indexed,
		skippedFiles: skipped,
		totalEntities: entities,
		totalEdges: edges,
		totalTimeMs:
			count(terminal?.totalTimeMs) ??
			count(terminal?.durationMs) ??
			count(terminal?.duration) ??
			(started ? Math.max(0, lastTimestamp - started.ts) : 0),
		status: terminal === null ? "running" : failed ? "failed" : "completed",
	};
}

export function deriveLspStage(
	events: readonly TelemetryEvent[],
): string | null {
	for (let index = events.length - 1; index >= 0; index--) {
		const event = events[index];
		if (
			event.kind === "index_done" ||
			event.kind === "index_completed" ||
			event.kind === "index_failed"
		)
			return null;
		if (event.kind === "lsp_progress" && typeof event.stage === "string")
			return event.stage;
	}
	return null;
}

export function countFailedFiles(events: readonly TelemetryEvent[]): number {
	let failures = 0;
	for (const event of events) {
		if (event.kind === "index_started") failures = 0;
		if (event.kind === "index_file_failed") failures += 1;
		if (event.kind === "index_done" || event.kind === "index_completed") {
			failures = Math.max(
				failures,
				count(event.failedFiles) ?? count(event.errors) ?? 0,
			);
		}
	}
	return failures;
}
