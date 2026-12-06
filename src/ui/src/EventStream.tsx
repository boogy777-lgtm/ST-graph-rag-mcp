import {
	AlertCircle,
	ChevronDown,
	ChevronLeft,
	ChevronRight,
	CircleCheck,
	CircleDot,
	Radio,
	Search,
} from "lucide-react";
import { type ReactElement, useEffect, useMemo, useRef, useState } from "react";
import type {
	TelemetryEvent,
	TelemetryEventKind,
	WsConnectionState,
} from "./types.js";

interface EventStreamProps {
	readonly events: readonly TelemetryEvent[];
	readonly visibleKinds?: ReadonlySet<TelemetryEventKind>;
	readonly hasEvents?: boolean;
	readonly filterKey?: string;
	readonly connectionState?: WsConnectionState;
	readonly paused?: boolean;
	readonly onInspectHistory?: () => void;
	readonly onResetFilters?: () => void;
}

const PAGE_SIZE = 100;

export function EventStream({
	events,
	visibleKinds,
	hasEvents = events.length > 0,
	filterKey = "",
	connectionState,
	paused = false,
	onInspectHistory,
	onResetFilters,
}: EventStreamProps): ReactElement {
	const [page, setPage] = useState(0);
	const scrollRef = useRef<HTMLElement>(null);
	const nearTop = useRef(true);
	const previousFilter = useRef(filterKey);
	const visible = useMemo(() => {
		const matching =
			visibleKinds && visibleKinds.size > 0
				? events.filter((event) => visibleKinds.has(event.kind))
				: events;
		return [...matching].sort((a, b) => b.ts - a.ts || b.id - a.id);
	}, [events, visibleKinds]);
	const pageCount = Math.max(1, Math.ceil(visible.length / PAGE_SIZE));
	const currentPage = Math.min(page, pageCount - 1);
	const rows = visible.slice(
		currentPage * PAGE_SIZE,
		(currentPage + 1) * PAGE_SIZE,
	);
	const firstRowKey = rows[0] ? `${rows[0].id}:${rows[0].ts}` : null;
	const previousFirstRow = useRef(firstRowKey);

	useEffect(() => {
		if (previousFilter.current === filterKey) return;
		previousFilter.current = filterKey;
		setPage(0);
		nearTop.current = true;
		if (scrollRef.current) scrollRef.current.scrollTop = 0;
	}, [filterKey]);

	useEffect(() => {
		if (previousFirstRow.current === firstRowKey) return;
		previousFirstRow.current = firstRowKey;
		if (nearTop.current && scrollRef.current) scrollRef.current.scrollTop = 0;
	}, [firstRowKey]);

	useEffect(() => {
		setPage((current) => Math.min(current, pageCount - 1));
	}, [pageCount]);

	function changePage(next: number): void {
		if (!paused) onInspectHistory?.();
		setPage(next);
		nearTop.current = true;
		if (scrollRef.current) scrollRef.current.scrollTop = 0;
	}

	if (visible.length === 0)
		return (
			<div className="empty-state flex min-h-64 flex-1 flex-col items-center justify-center gap-3 p-6 text-center">
				{hasEvents ? (
					<Search size={28} aria-hidden="true" className="text-fg-muted" />
				) : (
					<Radio size={28} aria-hidden="true" className="text-accent" />
				)}
				<h3 className="text-base font-semibold text-fg">
					{hasEvents ? "No matching events" : "No telemetry yet"}
				</h3>
				<p className="max-w-md text-sm text-fg-muted">
					{hasEvents
						? "Try a different search or include more event types."
						: connectionState?.status === "open"
							? "Run an MCP tool or start indexing. Events will appear here as the server reports them."
							: "Connect to the running MCP server to receive indexing, diagnostic and tool events."}
				</p>
				{hasEvents && onResetFilters && (
					<button
						type="button"
						className="button button-secondary"
						onClick={onResetFilters}
					>
						Clear filters
					</button>
				)}
			</div>
		);

	return (
		<div className="surface flex min-h-0 flex-1 flex-col overflow-hidden">
			<div className="flex flex-wrap items-center justify-between gap-2 border-b border-border px-4 py-3 text-xs text-fg-muted sm:px-5">
				<span>
					{visible.length.toLocaleString()} matching event
					{visible.length === 1 ? "" : "s"}
				</span>
				<span>Newest first · expand for full payload</span>
			</div>
			<section
				ref={scrollRef}
				onScroll={(event) => {
					nearTop.current = event.currentTarget.scrollTop < 24;
				}}
				className="min-h-0 flex-1 overflow-y-auto overscroll-contain"
				aria-label="Telemetry events"
			>
				{rows.map((event) => (
					<EventRow key={`${event.id}:${event.ts}`} event={event} />
				))}
			</section>
			{pageCount > 1 && (
				<div className="flex flex-wrap items-center justify-between gap-2 border-t border-border px-4 py-3 text-xs text-fg-muted">
					<span>
						Page {currentPage + 1} of {pageCount} · up to {PAGE_SIZE} events per
						page
					</span>
					<div className="flex gap-2">
						<button
							type="button"
							className="button button-secondary"
							disabled={currentPage === 0}
							onClick={() => changePage(currentPage - 1)}
							aria-label="Newer events"
						>
							<ChevronLeft size={16} aria-hidden="true" />
							Newer
						</button>
						<button
							type="button"
							className="button button-secondary"
							disabled={currentPage === pageCount - 1}
							onClick={() => changePage(currentPage + 1)}
							aria-label="Older events"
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

function EventRow({ event }: { readonly event: TelemetryEvent }): ReactElement {
	const isError =
		event.kind.includes("failed") || event.kind === "server_stopped";
	const isWarning =
		event.kind.includes("diagnostic") || event.kind === "bus_overflow";
	const isComplete =
		event.kind.includes("done") || event.kind.includes("completed");
	const Icon =
		isError || isWarning ? AlertCircle : isComplete ? CircleCheck : CircleDot;
	const tone = isError
		? "text-danger"
		: isWarning
			? "text-warning"
			: isComplete
				? "text-success"
				: "text-accent";
	const date = new Date(event.ts);
	const validDate = !Number.isNaN(date.getTime());
	const summary = Object.entries(event)
		.filter(([key]) => !["id", "ts", "kind"].includes(key))
		.map(
			([key, value]) =>
				`${key}: ${typeof value === "string" ? value : JSON.stringify(value)}`,
		)
		.join(" · ");
	return (
		<details className="group border-b border-border/70 last:border-0 open:bg-panel-2/40">
			<summary className="grid cursor-pointer list-none grid-cols-[auto_minmax(0,1fr)_auto] items-start gap-3 px-4 py-4 transition-colors hover:bg-panel-2/50 sm:px-5 [&::-webkit-details-marker]:hidden">
				<Icon size={16} aria-hidden="true" className={`mt-0.5 ${tone}`} />
				<div className="min-w-0 space-y-1">
					<div className="flex flex-wrap items-baseline gap-x-3 gap-y-1">
						<span className="break-all font-mono text-xs font-medium text-fg">
							{event.kind}
						</span>
						<time
							className="font-mono text-xs tabular-nums text-fg-muted"
							dateTime={validDate ? date.toISOString() : undefined}
							title={
								validDate ? date.toLocaleString() : "Timestamp unavailable"
							}
						>
							{validDate ? date.toLocaleTimeString() : "Time unavailable"}
						</time>
					</div>
					<p className="truncate text-xs text-fg-muted">
						{summary || "No additional payload"}
					</p>
				</div>
				<ChevronDown
					size={16}
					aria-hidden="true"
					className="text-fg-muted transition-transform group-open:rotate-180"
				/>
			</summary>
			<div className="px-4 pb-4 sm:px-5">
				<textarea
					readOnly
					rows={10}
					className="max-h-80 w-full resize-y overflow-auto rounded-lg border border-border bg-bg p-3 font-mono text-xs leading-relaxed text-fg-muted"
					aria-label={`Full payload for ${event.kind} event ${event.id}`}
					value={JSON.stringify(event, null, 2)}
				/>
			</div>
		</details>
	);
}
