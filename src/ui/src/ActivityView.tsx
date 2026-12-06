import * as Tabs from "@radix-ui/react-tabs";
import { Activity, Download, List, Pause, Play, Search, X } from "lucide-react";
import { type ReactElement, useEffect, useMemo, useRef, useState } from "react";
import { EventFilter } from "./EventFilter.js";
import { EventStream } from "./EventStream.js";
import { RadarPanel } from "./RadarPanel.js";
import {
	countByKind,
	type TelemetryEvent,
	type TelemetryEventKind,
	type WsConnectionState,
} from "./types.js";

type ActivityMode = "tools" | "raw";

interface ActivityFilters {
	readonly view: ActivityMode;
	readonly kinds: ReadonlySet<TelemetryEventKind>;
	readonly query: string;
}

interface PausedSnapshot {
	readonly events: readonly TelemetryEvent[];
	readonly keys: ReadonlySet<string>;
}

export function ActivityView({
	events,
	connectionState,
}: {
	readonly events: readonly TelemetryEvent[];
	readonly connectionState: WsConnectionState;
}): ReactElement {
	const [filters, setFilters] = useState<ActivityFilters>(readFilters);
	const [pausedSnapshot, setPausedSnapshot] = useState<PausedSnapshot | null>(
		null,
	);
	const [resumeKey, setResumeKey] = useState(0);
	const editingQuery = useRef(false);
	const rawEvents = pausedSnapshot?.events ?? events;
	const counts = useMemo(() => countByKind(rawEvents), [rawEvents]);
	const matchingEvents = useMemo(() => {
		const query = filters.query.trim().toLocaleLowerCase();
		return rawEvents.filter(
			(event) =>
				(filters.kinds.size === 0 || filters.kinds.has(event.kind)) &&
				(!query || JSON.stringify(event).toLocaleLowerCase().includes(query)),
		);
	}, [rawEvents, filters.kinds, filters.query]);
	const pendingCount = useMemo(
		() =>
			pausedSnapshot
				? events.filter((event) => !pausedSnapshot.keys.has(eventKey(event)))
						.length
				: 0,
		[events, pausedSnapshot],
	);

	useEffect(() => {
		const onHistory = (): void => {
			editingQuery.current = false;
			setFilters(readFilters());
		};
		window.addEventListener("popstate", onHistory);
		return () => window.removeEventListener("popstate", onHistory);
	}, []);

	function updateFilters(next: ActivityFilters, replace = false): void {
		setFilters(next);
		const url = new URL(window.location.href);
		url.searchParams.set("activityView", next.view);
		if (next.kinds.size > 0)
			url.searchParams.set("eventKinds", [...next.kinds].sort().join(","));
		else url.searchParams.delete("eventKinds");
		if (next.query) url.searchParams.set("eventQuery", next.query);
		else url.searchParams.delete("eventQuery");
		if (url.href !== window.location.href)
			window.history[replace ? "replaceState" : "pushState"](
				window.history.state,
				"",
				url,
			);
	}

	function pause(): void {
		setPausedSnapshot({
			events: [...events],
			keys: new Set(events.map(eventKey)),
		});
	}

	function resume(): void {
		setPausedSnapshot(null);
		setResumeKey((key) => key + 1);
	}

	function clearFilters(): void {
		editingQuery.current = false;
		updateFilters({ ...filters, query: "", kinds: new Set() });
	}

	function exportEvents(): void {
		const url = URL.createObjectURL(
			new Blob(
				[
					JSON.stringify(
						[...matchingEvents].sort((a, b) => b.ts - a.ts || b.id - a.id),
						null,
						2,
					),
				],
				{ type: "application/json" },
			),
		);
		const link = document.createElement("a");
		link.href = url;
		link.download = `st-activity-${new Date().toISOString().slice(0, 10)}.json`;
		document.body.append(link);
		link.click();
		link.remove();
		window.setTimeout(() => URL.revokeObjectURL(url), 1000);
	}

	return (
		<Tabs.Root
			value={filters.view}
			onValueChange={(view) => {
				editingQuery.current = false;
				updateFilters({ ...filters, view: view === "raw" ? "raw" : "tools" });
			}}
			className="flex h-full min-h-0 min-w-0 flex-col gap-4 p-4 sm:p-6"
		>
			<div className="flex flex-wrap items-center justify-between gap-3">
				<Tabs.List
					aria-label="Activity view"
					className="inline-flex max-w-full gap-1 rounded-xl border border-border bg-panel p-1"
				>
					<Tabs.Trigger
						value="tools"
						className="inline-flex min-h-10 items-center justify-center gap-2 rounded-lg px-3 py-2 text-sm font-medium text-fg-muted transition-colors hover:text-fg data-[state=active]:bg-panel-2 data-[state=active]:text-fg"
					>
						<Activity size={16} aria-hidden="true" />
						Tool calls
					</Tabs.Trigger>
					<Tabs.Trigger
						value="raw"
						className="inline-flex min-h-10 items-center justify-center gap-2 rounded-lg px-3 py-2 text-sm font-medium text-fg-muted transition-colors hover:text-fg data-[state=active]:bg-panel-2 data-[state=active]:text-fg"
					>
						<List size={16} aria-hidden="true" />
						Raw events
					</Tabs.Trigger>
				</Tabs.List>
				{filters.view === "raw" && (
					<div className="flex flex-wrap gap-2">
						<button
							type="button"
							className="button button-secondary"
							aria-pressed={pausedSnapshot !== null}
							onClick={() => (pausedSnapshot ? resume() : pause())}
						>
							{pausedSnapshot ? (
								<Play size={15} aria-hidden="true" />
							) : (
								<Pause size={15} aria-hidden="true" />
							)}
							{pausedSnapshot ? "Resume live" : "Pause updates"}
							{pausedSnapshot && pendingCount > 0 && (
								<span className="rounded bg-accent/15 px-1.5 py-0.5 text-xs tabular-nums text-accent">
									{pendingCount.toLocaleString()} new
								</span>
							)}
						</button>
						<button
							type="button"
							className="button button-secondary"
							onClick={exportEvents}
							disabled={matchingEvents.length === 0}
							title="Download all matching events from the current buffer"
						>
							<Download size={15} aria-hidden="true" />
							Export JSON
						</button>
					</div>
				)}
			</div>
			<div className="space-y-3">
				<div className="max-w-xl space-y-1.5">
					<label className="field-label" htmlFor="activity-search">
						{filters.view === "tools"
							? "Search tool calls"
							: "Search raw events"}
					</label>
					<div className="relative">
						<Search
							size={16}
							aria-hidden="true"
							className="pointer-events-none absolute left-3 top-1/2 -translate-y-1/2 text-fg-muted"
						/>
						<input
							id="activity-search"
							type="search"
							className="field-input w-full !pl-10 !pr-10"
							value={filters.query}
							placeholder={
								filters.view === "tools"
									? "Tool name, arguments, status or error…"
									: "Event type, file path or payload…"
							}
							onChange={(event) => {
								updateFilters(
									{ ...filters, query: event.target.value },
									editingQuery.current,
								);
								editingQuery.current = true;
							}}
							onBlur={() => {
								editingQuery.current = false;
							}}
						/>
						{filters.query && (
							<button
								type="button"
								className="icon-button absolute right-1 top-1/2 -translate-y-1/2"
								onClick={() => {
									editingQuery.current = false;
									updateFilters({ ...filters, query: "" });
								}}
								aria-label="Clear activity search"
							>
								<X size={15} aria-hidden="true" />
							</button>
						)}
					</div>
				</div>
				{filters.view === "raw" && (
					<details className="rounded-lg border border-border bg-panel px-3 py-2">
						<summary className="cursor-pointer text-sm font-medium text-fg-muted">
							Event types{" "}
							<span className="ml-2 text-xs text-accent">
								{filters.kinds.size > 0
									? `${filters.kinds.size} selected`
									: "All included"}
							</span>
						</summary>
						<div className="mt-3 max-h-40 overflow-y-auto">
							<EventFilter
								counts={counts}
								visibleKinds={filters.kinds}
								onClear={() => updateFilters({ ...filters, kinds: new Set() })}
								onToggle={(kind) => {
									const kinds = new Set(filters.kinds);
									if (kinds.has(kind)) kinds.delete(kind);
									else kinds.add(kind);
									updateFilters({ ...filters, kinds });
								}}
							/>
						</div>
					</details>
				)}
			</div>
			{pausedSnapshot && filters.view === "raw" && (
				<p
					role="status"
					className="notice notice-warning flex items-start gap-2"
				>
					<Pause size={16} aria-hidden="true" className="mt-0.5 shrink-0" />
					<span>Snapshot paused. Resume to return to the live buffer.</span>
				</p>
			)}
			<Tabs.Content
				value="tools"
				className="flex min-h-0 flex-1 flex-col data-[state=inactive]:hidden"
			>
				<RadarPanel
					events={events}
					query={filters.query}
					connectionState={connectionState}
					onResetFilters={() => updateFilters({ ...filters, query: "" })}
				/>
			</Tabs.Content>
			<Tabs.Content
				value="raw"
				className="flex min-h-0 flex-1 flex-col data-[state=inactive]:hidden"
			>
				<EventStream
					events={matchingEvents}
					hasEvents={rawEvents.length > 0}
					filterKey={`${filters.query}|${[...filters.kinds].sort().join(",")}|${resumeKey}`}
					connectionState={connectionState}
					paused={pausedSnapshot !== null}
					onInspectHistory={pause}
					onResetFilters={clearFilters}
				/>
			</Tabs.Content>
			<p className="text-xs leading-relaxed text-fg-muted">
				{filters.view === "raw"
					? "Recent events retained in this session. Opening older pages pauses the view for inspection."
					: "Calls are correlated from retained start and completion events. This view does not show full tool results."}
			</p>
		</Tabs.Root>
	);
}

function eventKey(event: TelemetryEvent): string {
	return `${event.id}:${event.ts}`;
}

function readFilters(): ActivityFilters {
	const params = new URLSearchParams(window.location.search);
	const kinds = (params.get("eventKinds") ?? "")
		.split(",")
		.filter((kind) =>
			/^[a-z][a-z0-9_]{0,80}$/.test(kind),
		) as TelemetryEventKind[];
	return {
		view: params.get("activityView") === "raw" ? "raw" : "tools",
		kinds: new Set(kinds),
		query: params.get("eventQuery") ?? "",
	};
}
