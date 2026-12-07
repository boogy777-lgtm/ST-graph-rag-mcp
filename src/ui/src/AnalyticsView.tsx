import * as AlertDialog from "@radix-ui/react-alert-dialog";
import { Download, RefreshCw, TriangleAlert } from "lucide-react";
import { type ReactElement, useEffect, useMemo, useRef, useState } from "react";
import { type ConnectivityData, HealthScore } from "./HealthScore.js";
import { type HotspotData, HotspotsPanel } from "./HotspotsPanel.js";
import {
	countFailedFiles,
	deriveIndexRun,
	isEventAfter,
	StatsPanel,
} from "./StatsPanel.js";
import {
	asSqliteStats,
	type TelemetryEvent,
	type WsConnectionState,
} from "./types.js";

type IndexMode = "incremental" | "full" | "wipe";
type Action = IndexMode | "export";
interface ActionNotice {
	readonly tone: "info" | "success" | "error";
	readonly text: string;
	readonly retry?: Action;
}
interface Resource<T> {
	readonly data: T | null;
	readonly error: string | null;
	readonly loading: boolean;
	readonly updatedAt: number | null;
}

export function AnalyticsView({
	events,
	connectionState,
	snapshotVersion = 0,
}: {
	readonly events: readonly TelemetryEvent[];
	readonly connectionState: WsConnectionState;
	readonly snapshotVersion?: number;
}): ReactElement {
	const online = connectionState.status === "open";
	const sqlite = useMemo(() => {
		for (let index = events.length - 1; index >= 0; index--) {
			const stats = asSqliteStats(events[index]);
			if (stats) return stats;
		}
		return null;
	}, [events]);
	const indexRun = useMemo(() => deriveIndexRun(events), [events]);
	const failedFiles = useMemo(() => countFailedFiles(events), [events]);
	const latestIndexEvent = useMemo(
		() =>
			[...events]
				.reverse()
				.find(
					(event) =>
						event.kind === "index_started" ||
						event.kind === "index_done" ||
						event.kind === "index_completed" ||
						event.kind === "index_failed",
				),
		[events],
	);
	const refreshKey = `${snapshotVersion}:${latestIndexEvent?.id ?? 0}`;
	const health = useAnalyticsResource(
		"/api/analytics/health",
		parseConnectivity,
		online,
		refreshKey,
	);
	const hotspots = useAnalyticsResource(
		"/api/analytics/hotspots",
		parseHotspots,
		online,
		refreshKey,
	);
	const [pending, setPending] = useState<Action | null>(null);
	const [awaitingIndex, setAwaitingIndex] = useState<{
		readonly id: number;
		readonly ts: number;
	} | null>(null);
	const [progressDelayed, setProgressDelayed] = useState(false);
	const [notice, setNotice] = useState<ActionNotice | null>(null);
	const [wipeOpen, setWipeOpen] = useState(false);
	const request = useRef<AbortController | null>(null);
	const cancelButton = useRef<HTMLButtonElement>(null);
	const isIndexing = indexRun?.status === "running";
	const disabled =
		!online || pending !== null || awaitingIndex !== null || isIndexing;

	useEffect(() => () => request.current?.abort(), []);
	useEffect(() => {
		if (!awaitingIndex) return;
		const newestEvent = events.at(-1);
		const serverRestarted =
			events.some(
				(event) =>
					event.kind === "server_started" && isEventAfter(event, awaitingIndex),
			) ||
			(newestEvent !== undefined &&
				newestEvent.id < awaitingIndex.id &&
				newestEvent.ts > awaitingIndex.ts);
		if (!latestIndexEvent || !isEventAfter(latestIndexEvent, awaitingIndex)) {
			if (serverRestarted) {
				setAwaitingIndex(null);
				setNotice({
					tone: "info",
					text: "The server restarted before indexing was confirmed. Check the workspace, then start a new sync if needed.",
				});
			}
			return;
		}
		setAwaitingIndex(null);
		setNotice({
			tone: "info",
			text:
				latestIndexEvent.kind === "index_started"
					? "Indexing started. Progress is shown below."
					: "The indexing run has finished. Review its result below.",
		});
	}, [awaitingIndex, latestIndexEvent, events]);
	useEffect(() => {
		setProgressDelayed(false);
		if (!awaitingIndex) return;
		const timer = setTimeout(() => setProgressDelayed(true), 15_000);
		return () => clearTimeout(timer);
	}, [awaitingIndex]);

	async function runAction(action: Action): Promise<void> {
		if (disabled || request.current) return;
		const controller = new AbortController();
		request.current = controller;
		setPending(action);
		setNotice({
			tone: "info",
			text:
				action === "export"
					? "Exporting the indexed workspace to Obsidian…"
					: "Starting workspace indexing…",
		});
		const previousEvent = events.at(-1);
		const marker = {
			id: previousEvent?.id ?? 0,
			ts: previousEvent?.ts ?? Date.now(),
		};
		try {
			const response = await fetch(
				action === "export" ? "/api/actions/obsidian" : "/api/actions/index",
				{
					method: "POST",
					headers: { "Content-Type": "application/json" },
					body:
						action === "export" ? undefined : JSON.stringify({ mode: action }),
					signal: controller.signal,
				},
			);
			const result = await readResponse(response);
			if (!isRecord(result) || result.ok !== true)
				throw new Error("The server did not confirm the action.");
			if (controller.signal.aborted) return;
			if (action === "export") {
				if (!isCount(result.filesWritten) || !isCount(result.filesSkipped))
					throw new Error("The export response did not include file counts.");
				setNotice({
					tone: "success",
					text: `Export complete: ${formatCount(result.filesWritten)} files written, ${formatCount(result.filesSkipped)} unchanged.${typeof result.vaultPath === "string" ? ` Saved to ${result.vaultPath}.` : ""}`,
				});
			} else {
				setAwaitingIndex(marker);
				setNotice({
					tone: "info",
					text: "Index request accepted. Waiting for progress from the server…",
				});
			}
		} catch (error) {
			if (!controller.signal.aborted)
				setNotice({
					tone: "error",
					text: `${action === "export" ? "Export" : "Indexing request"} failed. ${errorMessage(error)}`,
					retry: action,
				});
		} finally {
			if (!controller.signal.aborted) setPending(null);
			if (request.current === controller) request.current = null;
		}
	}

	const processedFiles = indexRun
		? indexRun.indexedFiles + indexRun.skippedFiles + failedFiles
		: 0;
	const progress =
		indexRun && indexRun.totalFiles > 0
			? Math.min(100, Math.round((processedFiles / indexRun.totalFiles) * 100))
			: 0;
	return (
		<div className="h-full overflow-y-auto p-4 sm:p-6">
			<div className="mx-auto max-w-7xl space-y-6">
				{!online && (
					<p className="notice notice-warning" role="status">
						Live updates are paused. Saved values may be out of date; workspace
						actions become available after reconnection.
					</p>
				)}
				<StatsPanel sqlite={sqlite} />
				<section
					className="surface p-5 sm:p-6"
					aria-labelledby="workspace-actions-heading"
				>
					<div className="mb-4">
						<h2
							id="workspace-actions-heading"
							className="text-base font-semibold"
						>
							Workspace actions
						</h2>
						<p className="mt-1 text-sm text-fg-muted">
							Update the saved graph or export linked notes to the workspace’s
							Obsidian vault.
						</p>
					</div>
					<div className="flex flex-wrap gap-2">
						<button
							type="button"
							className="button button-primary"
							disabled={disabled}
							onClick={() => void runAction("incremental")}
						>
							<RefreshCw size={16} aria-hidden="true" />
							{pending === "incremental"
								? "Starting sync…"
								: "Sync changed files"}
						</button>
						<button
							type="button"
							className="button button-secondary"
							disabled={disabled}
							onClick={() => void runAction("full")}
						>
							{pending === "full" ? "Starting re-index…" : "Re-index all files"}
						</button>
						<AlertDialog.Root open={wipeOpen} onOpenChange={setWipeOpen}>
							<AlertDialog.Trigger asChild>
								<button
									type="button"
									className="button button-danger"
									disabled={disabled}
								>
									{pending === "wipe" ? "Starting rebuild…" : "Clear & rebuild"}
								</button>
							</AlertDialog.Trigger>
							<AlertDialog.Portal>
								<AlertDialog.Overlay className="dialog-overlay" />
								<AlertDialog.Content
									className="dialog-content"
									onOpenAutoFocus={(event) => {
										event.preventDefault();
										cancelButton.current?.focus();
									}}
								>
									<TriangleAlert
										size={24}
										className="mb-4 text-warning"
										aria-hidden="true"
									/>
									<AlertDialog.Title className="text-xl font-semibold">
										Clear the indexed graph?
									</AlertDialog.Title>
									<AlertDialog.Description className="mt-3 text-sm leading-relaxed text-fg-muted">
										The current workspace’s indexed data will be deleted before
										its ST files are indexed again. Source files are kept. The
										graph may be incomplete until the rebuild finishes.
									</AlertDialog.Description>
									<div className="dialog-actions mt-6">
										<AlertDialog.Cancel asChild>
											<button
												ref={cancelButton}
												type="button"
												className="button button-secondary"
											>
												Keep current graph
											</button>
										</AlertDialog.Cancel>
										<AlertDialog.Action asChild>
											<button
												type="button"
												className="button button-danger"
												disabled={disabled}
												onClick={() => void runAction("wipe")}
											>
												Clear & rebuild graph
											</button>
										</AlertDialog.Action>
									</div>
								</AlertDialog.Content>
							</AlertDialog.Portal>
						</AlertDialog.Root>
						<button
							type="button"
							className="button button-secondary sm:ml-auto"
							disabled={disabled}
							onClick={() => void runAction("export")}
						>
							<Download size={16} aria-hidden="true" />
							{pending === "export" ? "Exporting…" : "Export to Obsidian"}
						</button>
					</div>
					{(isIndexing || awaitingIndex !== null) && (
						<p className="mt-3 text-xs text-fg-muted">
							Workspace actions are paused while indexing is in progress.
						</p>
					)}
					<div aria-live="polite" aria-atomic="true">
						{notice && (
							<div
								className={`notice mt-4 ${notice.tone === "error" ? "notice-error" : ""}`}
							>
								<p className="break-words text-sm">{notice.text}</p>
								{notice.retry && (
									<button
										type="button"
										className="button button-secondary mt-3"
										disabled={disabled}
										onClick={() =>
											notice.retry === "wipe"
												? setWipeOpen(true)
												: void runAction(notice.retry as Action)
										}
									>
										Try again
									</button>
								)}
							</div>
						)}
					</div>
					{progressDelayed && (
						<p className="notice notice-warning mt-3 text-sm" role="status">
							Progress has not arrived yet. Indexing may still be starting.{" "}
							<a className="underline underline-offset-4" href="#settings">
								Check the connection
							</a>{" "}
							to reconnect and retrieve the latest status before starting
							another run.
						</p>
					)}
				</section>
				<section
					className="surface p-5 sm:p-6"
					aria-labelledby="index-run-heading"
				>
					<div className="flex flex-wrap items-center justify-between gap-3">
						<h2 id="index-run-heading" className="text-base font-semibold">
							Latest indexing run
						</h2>
						{indexRun && (
							<span
								className={`rounded-full border border-border px-3 py-1 text-xs font-medium ${indexRun.status === "failed" ? "text-warning" : indexRun.status === "running" ? "text-accent" : "text-success"}`}
							>
								{indexRun.status === "running"
									? online
										? "Indexing"
										: "Last seen indexing"
									: indexRun.status === "failed"
										? failedFiles > 0
											? "Finished with file errors"
											: "Failed"
										: "Completed"}
							</span>
						)}
					</div>
					{!indexRun ? (
						<p className="mt-3 text-sm text-fg-muted">
							No indexing run has been observed in this session. Open a
							workspace in your MCP client, then sync its ST files.
						</p>
					) : (
						<div className="mt-4">
							<p
								className="break-all font-mono text-xs leading-relaxed text-fg-muted"
								translate="no"
							>
								{indexRun.workspace}
							</p>
							{indexRun.totalFiles > 0 && (
								<div className="mt-4">
									<div className="mb-2 flex items-center justify-between gap-3 text-sm">
										<span>
											{formatCount(
												Math.min(processedFiles, indexRun.totalFiles),
											)}{" "}
											of {formatCount(indexRun.totalFiles)} files processed
										</span>
										<span className="tabular-nums">{progress}%</span>
									</div>
									<progress
										className="index-progress"
										max={100}
										value={progress}
										aria-label="Indexing files processed"
									/>
								</div>
							)}
							<dl className="mt-4 grid grid-cols-2 gap-4 sm:grid-cols-4">
								<RunMetric
									label="Indexed"
									value={formatCount(indexRun.indexedFiles)}
								/>
								<RunMetric
									label="Unchanged"
									value={formatCount(indexRun.skippedFiles)}
								/>
								<RunMetric
									label="File errors"
									value={formatCount(failedFiles)}
								/>
								<RunMetric
									label={
										indexRun.status === "running"
											? "Reported elapsed"
											: "Duration"
									}
									value={`${new Intl.NumberFormat(undefined, { maximumFractionDigits: 1 }).format(indexRun.totalTimeMs / 1000)} s`}
								/>
							</dl>
							{failedFiles > 0 && (
								<p className="notice notice-warning mt-4 text-sm">
									{formatCount(failedFiles)}{" "}
									{failedFiles === 1 ? "file could" : "files could"} not be
									indexed. Review the file errors in Activity before retrying.
								</p>
							)}
						</div>
					)}
				</section>
				<div className="grid items-start gap-6 xl:grid-cols-2">
					<HealthScore
						{...health.resource}
						online={online}
						onRetry={health.refresh}
					/>
					<HotspotsPanel
						{...hotspots.resource}
						online={online}
						onRetry={hotspots.refresh}
					/>
				</div>
			</div>
		</div>
	);
}

function RunMetric({
	label,
	value,
}: {
	readonly label: string;
	readonly value: string;
}): ReactElement {
	return (
		<div>
			<dt className="text-xs text-fg-muted">{label}</dt>
			<dd className="mt-1 text-lg font-semibold tabular-nums">{value}</dd>
		</div>
	);
}

function useAnalyticsResource<T>(
	path: string,
	parse: (value: unknown) => T,
	online: boolean,
	refreshKey: string,
): { resource: Resource<T>; refresh: () => void } {
	const [resource, setResource] = useState<Resource<T>>({
		data: null,
		error: null,
		loading: online,
		updatedAt: null,
	});
	const [attempt, setAttempt] = useState(0);
	const activeRequest = useRef<{
		readonly generation: string;
		readonly attempt: number;
	} | null>(null);
	useEffect(() => {
		if (!online) {
			setResource((previous) => ({ ...previous, loading: false }));
			return;
		}
		const controller = new AbortController();
		const identity = { generation: refreshKey, attempt };
		activeRequest.current = identity;
		const isCurrentRequest = () =>
			!controller.signal.aborted && activeRequest.current === identity;
		let timer: ReturnType<typeof setTimeout>;
		async function load(): Promise<void> {
			setResource((previous) => ({ ...previous, loading: true }));
			try {
				const response = await fetch(path, {
					signal: controller.signal,
					cache: "no-store",
				});
				const data = parse(await readResponse(response));
				if (isCurrentRequest())
					setResource({
						data,
						loading: false,
						error: null,
						updatedAt: Date.now(),
					});
			} catch (error) {
				if (isCurrentRequest())
					setResource((previous) => ({
						...previous,
						loading: false,
						error: errorMessage(error),
					}));
			} finally {
				if (isCurrentRequest()) timer = setTimeout(() => void load(), 10_000);
			}
		}
		void load();
		return () => {
			controller.abort();
			clearTimeout(timer);
			if (activeRequest.current === identity) activeRequest.current = null;
		};
	}, [path, parse, online, refreshKey, attempt]);
	return { resource, refresh: () => setAttempt((value) => value + 1) };
}

async function readResponse(response: Response): Promise<unknown> {
	let value: unknown;
	try {
		value = await response.json();
	} catch {
		throw new Error(
			response.ok
				? "The server returned an unreadable response."
				: `The server returned HTTP ${response.status}.`,
		);
	}
	if (isRecord(value) && typeof value.error === "string") {
		if (/no active workspace/i.test(value.error))
			throw new Error("Open a workspace in your MCP client, then try again.");
		if (/no db|not initialized/i.test(value.error))
			throw new Error(
				"The workspace index is not ready. Index its ST files, then refresh.",
			);
		throw new Error(value.error.slice(0, 300));
	}
	if (!response.ok)
		throw new Error(
			`The server returned HTTP ${response.status}. Try again when it is available.`,
		);
	return value;
}

function isRecord(value: unknown): value is Record<string, unknown> {
	return typeof value === "object" && value !== null;
}

function isCount(value: unknown): value is number {
	return typeof value === "number" && Number.isFinite(value) && value >= 0;
}

function parseConnectivity(value: unknown): ConnectivityData {
	if (
		!isRecord(value) ||
		!isCount(value.totalNodes) ||
		!isCount(value.isolatedNodes) ||
		!isCount(value.fbCount) ||
		!isCount(value.prgCount) ||
		value.isolatedNodes > value.totalNodes
	)
		throw new Error("The server returned invalid connectivity data.");
	return {
		totalNodes: value.totalNodes,
		isolatedNodes: value.isolatedNodes,
		fbCount: value.fbCount,
		prgCount: value.prgCount,
	};
}

function parseHotspots(value: unknown): readonly HotspotData[] {
	if (
		!Array.isArray(value) ||
		!value.every(
			(item: unknown) =>
				isRecord(item) &&
				typeof item.name === "string" &&
				isCount(item.dependents_count),
		)
	)
		throw new Error("The server returned invalid reference data.");
	return (value as HotspotData[])
		.slice(0, 10)
		.sort((a, b) => b.dependents_count - a.dependents_count);
}

function errorMessage(error: unknown): string {
	return error instanceof Error
		? error.message
		: "The request could not be completed. Check the server connection and try again.";
}

function formatCount(value: number): string {
	return new Intl.NumberFormat().format(value);
}
