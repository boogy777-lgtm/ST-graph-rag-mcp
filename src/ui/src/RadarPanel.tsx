import {
	Activity,
	ChevronDown,
	ChevronLeft,
	ChevronRight,
	CircleCheck,
	CircleX,
	Clock3,
	Search,
} from "lucide-react";
import { type ReactElement, useEffect, useMemo, useRef, useState } from "react";
import {
	deriveToolCalls,
	type TelemetryEvent,
	type ToolCallRow,
	type WsConnectionState,
} from "./types.js";

interface RadarPanelProps {
	readonly events: readonly TelemetryEvent[];
	readonly limit?: number;
	readonly query?: string;
	readonly connectionState?: WsConnectionState;
	readonly onResetFilters?: () => void;
}

export function RadarPanel({
	events,
	limit = 50,
	query = "",
	connectionState,
	onResetFilters,
}: RadarPanelProps): ReactElement {
	const calls = useMemo(() => deriveToolCalls(events, events.length), [events]);
	const rows = useMemo(() => {
		const search = query.trim().toLocaleLowerCase();
		return search
			? calls.filter((row) =>
					[
						row.tool,
						row.callId,
						row.argsPreview,
						row.error ?? "",
						row.status,
						row.status === "running" && connectionState?.status !== "open"
							? "awaiting confirmation unconfirmed"
							: "",
					].some((value) => value.toLocaleLowerCase().includes(search)),
				)
			: calls;
	}, [calls, query, connectionState?.status]);
	const [page, setPage] = useState(0);
	const pageSize = Math.max(1, Math.min(100, limit));
	const pageCount = Math.max(1, Math.ceil(rows.length / pageSize));
	const currentPage = Math.min(page, pageCount - 1);
	const scrollRef = useRef<HTMLElement>(null);
	const previousQuery = useRef(query);
	const summary = useMemo(
		() => ({
			running: rows.filter((row) => row.status === "running").length,
			completed: rows.filter((row) => row.status === "completed").length,
			failed: rows.filter((row) => row.status === "failed").length,
		}),
		[rows],
	);

	useEffect(() => {
		if (previousQuery.current === query) return;
		previousQuery.current = query;
		setPage(0);
		if (scrollRef.current) scrollRef.current.scrollTop = 0;
	}, [query]);

	useEffect(() => {
		setPage((current) => Math.min(current, pageCount - 1));
	}, [pageCount]);

	function changePage(next: number): void {
		setPage(next);
		if (scrollRef.current) scrollRef.current.scrollTop = 0;
	}

	if (rows.length === 0)
		return (
			<div className="empty-state flex min-h-64 flex-1 flex-col items-center justify-center gap-3 p-6 text-center">
				{calls.length > 0 ? (
					<Search size={28} aria-hidden="true" className="text-fg-muted" />
				) : (
					<Activity size={28} aria-hidden="true" className="text-accent" />
				)}
				<h3 className="text-base font-semibold text-fg">
					{calls.length > 0
						? "No matching tool calls"
						: "Ready for the next tool call"}
				</h3>
				<p className="max-w-md text-sm text-fg-muted">
					{calls.length > 0
						? "Search by tool name, arguments, status or error message."
						: connectionState?.status === "open"
							? "Ask your MCP client to search, index or analyse ST code. Each call will appear here with its outcome and duration."
							: "Tool activity will appear when the MCP server reconnects and your client invokes a tool."}
				</p>
				{calls.length > 0 && onResetFilters && (
					<button
						type="button"
						className="button button-secondary"
						onClick={onResetFilters}
					>
						Clear search
					</button>
				)}
			</div>
		);

	return (
		<div className="surface flex min-h-0 flex-1 flex-col overflow-hidden">
			<div className="flex flex-wrap items-center justify-between gap-3 border-b border-border px-4 py-3 text-xs sm:px-5">
				<span className="text-fg-muted">
					{rows.length.toLocaleString()}
					{rows.length !== calls.length
						? ` of ${calls.length.toLocaleString()}`
						: ""}{" "}
					call{calls.length === 1 ? "" : "s"} · newest first
				</span>
				<div className="flex flex-wrap gap-x-4 gap-y-2">
					<span className="flex items-center gap-1.5 text-warning">
						<Clock3 size={13} aria-hidden="true" />
						{summary.running}{" "}
						{connectionState?.status === "open" ? "running" : "unconfirmed"}
					</span>
					<span className="flex items-center gap-1.5 text-success">
						<CircleCheck size={13} aria-hidden="true" />
						{summary.completed} completed
					</span>
					<span className="flex items-center gap-1.5 text-danger">
						<CircleX size={13} aria-hidden="true" />
						{summary.failed} failed
					</span>
				</div>
			</div>
			<section
				ref={scrollRef}
				className="min-h-0 flex-1 overflow-y-auto overscroll-contain"
				aria-label="MCP tool calls"
			>
				{rows
					.slice(currentPage * pageSize, (currentPage + 1) * pageSize)
					.map((row) => (
						<CallRow
							key={row.callId}
							row={row}
							connected={connectionState?.status === "open"}
						/>
					))}
			</section>
			{pageCount > 1 && (
				<div className="flex flex-wrap items-center justify-between gap-2 border-t border-border px-4 py-3 text-xs text-fg-muted">
					<span>
						Page {currentPage + 1} of {pageCount} · {pageSize} calls per page
					</span>
					<div className="flex gap-2">
						<button
							type="button"
							className="button button-secondary"
							disabled={currentPage === 0}
							onClick={() => changePage(currentPage - 1)}
							aria-label="Newer tool calls"
						>
							<ChevronLeft size={16} aria-hidden="true" />
							Newer
						</button>
						<button
							type="button"
							className="button button-secondary"
							disabled={currentPage === pageCount - 1}
							onClick={() => changePage(currentPage + 1)}
							aria-label="Older tool calls"
						>
							Older
							<ChevronRight size={16} aria-hidden="true" />
						</button>
					</div>
				</div>
			)}
		</div>
	);
}

function CallRow({
	row,
	connected,
}: {
	readonly row: ToolCallRow;
	readonly connected: boolean;
}): ReactElement {
	const Icon =
		row.status === "failed"
			? CircleX
			: row.status === "completed"
				? CircleCheck
				: Clock3;
	const tone =
		row.status === "failed"
			? "text-danger"
			: row.status === "completed"
				? "text-success"
				: "text-warning";
	const status =
		row.status === "running"
			? connected
				? "Running"
				: "Awaiting confirmation"
			: row.status === "completed"
				? "Completed"
				: "Failed";
	const date = new Date(row.startedAt);
	const validDate = !Number.isNaN(date.getTime());
	return (
		<details className="group border-b border-border/70 last:border-0 open:bg-panel-2/40">
			<summary className="grid cursor-pointer list-none grid-cols-[auto_minmax(0,1fr)_auto] items-start gap-3 px-4 py-4 transition-colors hover:bg-panel-2/50 sm:px-5 [&::-webkit-details-marker]:hidden">
				<Icon size={18} aria-hidden="true" className={`mt-0.5 ${tone}`} />
				<div className="min-w-0 space-y-2">
					<div className="flex flex-wrap items-center gap-x-3 gap-y-1">
						<span className="break-all font-mono text-sm font-medium text-fg">
							{row.tool}
						</span>
						<span className={`text-xs font-medium ${tone}`}>{status}</span>
					</div>
					<p className="truncate text-xs text-fg-muted">
						{row.error ||
							row.argsPreview ||
							"Arguments not included in the available telemetry"}
					</p>
					<div className="flex flex-wrap gap-x-4 gap-y-1 text-xs text-fg-muted">
						<time
							dateTime={validDate ? date.toISOString() : undefined}
							title={validDate ? date.toLocaleString() : undefined}
							className="font-mono tabular-nums"
						>
							{validDate ? date.toLocaleTimeString() : "Time unavailable"}
						</time>
						<span className="tabular-nums">{formatDuration(row)}</span>
					</div>
				</div>
				<ChevronDown
					size={16}
					aria-hidden="true"
					className="text-fg-muted transition-transform group-open:rotate-180"
				/>
			</summary>
			<div className="space-y-3 px-4 pb-4 sm:px-5">
				<dl className="grid gap-1 rounded-lg border border-border bg-bg p-3 text-xs">
					<dt className="text-fg-muted">Call ID</dt>
					<dd className="break-all font-mono text-fg">{row.callId}</dd>
					<dt className="mt-2 text-fg-muted">Arguments preview</dt>
					<dd className="whitespace-pre-wrap break-all font-mono text-fg">
						{row.argsPreview || "Not available in retained telemetry."}
					</dd>
					{row.error && (
						<>
							<dt className="mt-2 text-danger">Error</dt>
							<dd className="whitespace-pre-wrap break-words font-mono text-danger">
								{row.error}
							</dd>
						</>
					)}
				</dl>
				{row.status === "running" && !connected && (
					<p className="text-xs text-warning">
						The connection was interrupted before a completion event was
						received. The current call status is unknown.
					</p>
				)}
			</div>
		</details>
	);
}

function formatDuration(row: ToolCallRow): string {
	if (row.status === "running") return "Duration pending";
	if (row.durationMs === null) return "Duration not reported";
	if (row.durationMs < 1000) return `${Math.round(row.durationMs)} ms`;
	return `${(row.durationMs / 1000).toFixed(2)} s`;
}
