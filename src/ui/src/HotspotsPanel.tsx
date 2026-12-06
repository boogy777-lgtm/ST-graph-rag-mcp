import { GitBranch, RefreshCw } from "lucide-react";
import type { ReactElement } from "react";

export interface HotspotData {
	readonly name: string;
	readonly dependents_count: number;
}

interface HotspotsPanelProps {
	readonly data: readonly HotspotData[] | null;
	readonly error: string | null;
	readonly loading: boolean;
	readonly online: boolean;
	readonly updatedAt: number | null;
	readonly onRetry: () => void;
}

export function HotspotsPanel({
	data,
	error,
	loading,
	online,
	updatedAt,
	onRetry,
}: HotspotsPanelProps): ReactElement {
	const maximum = Math.max(
		1,
		...(data ?? []).map((item) => item.dependents_count),
	);
	return (
		<section
			className="surface min-w-0 p-5 sm:p-6"
			aria-labelledby="hotspots-heading"
			aria-busy={loading}
		>
			<div className="flex items-start justify-between gap-3">
				<div>
					<h2
						id="hotspots-heading"
						className="flex items-center gap-2 text-base font-semibold"
					>
						<GitBranch size={18} aria-hidden="true" />
						Most referenced entities
					</h2>
					<p className="mt-1 text-sm text-fg-muted">
						Up to 10 entities, ranked by incoming relationships.
					</p>
				</div>
				<button
					type="button"
					className="icon-button shrink-0"
					aria-label="Refresh most referenced entities"
					onClick={onRetry}
					disabled={loading || !online}
				>
					<RefreshCw size={16} aria-hidden="true" />
				</button>
			</div>
			{error && (
				<p className="notice notice-error mt-4 text-sm" role="status">
					{data ? "Showing the last snapshot. " : ""}
					{error}{" "}
					{online ? "Use refresh to try again." : "Reconnect to refresh."}
				</p>
			)}
			{data === null ? (
				<div className="empty-state min-h-44" role="status">
					{loading
						? "Loading references…"
						: online
							? "No reference snapshot available."
							: "Connect to the server to load references."}
				</div>
			) : data.length === 0 ? (
				<div className="empty-state min-h-44">
					<p className="font-medium text-fg">No relationships recorded</p>
					<p className="mt-2 text-sm text-fg-muted">
						References appear after related ST entities have been indexed.
					</p>
				</div>
			) : (
				<ol
					className="mt-5 space-y-4"
					aria-label="Entities ranked by incoming relationship count"
				>
					{data.map((item, index) => (
						<li
							key={item.name}
							className="grid min-w-0 grid-cols-[1.5rem_minmax(0,1fr)_auto] items-start gap-x-3 gap-y-1"
						>
							<span
								className="pt-0.5 text-xs tabular-nums text-fg-dim"
								aria-hidden="true"
							>
								{index + 1}
							</span>
							<span
								className="min-w-0 break-all font-mono text-xs leading-relaxed text-fg"
								translate="no"
							>
								{item.name}
							</span>
							<span className="text-sm font-semibold tabular-nums">
								{new Intl.NumberFormat().format(item.dependents_count)}
								<span className="sr-only"> incoming relationships</span>
							</span>
							<div
								className="col-start-2 col-end-4 h-1 overflow-hidden rounded-full bg-panel-2"
								aria-hidden="true"
							>
								<div
									className="h-full rounded-full bg-accent/70"
									style={{
										width: `${(item.dependents_count / maximum) * 100}%`,
									}}
								/>
							</div>
						</li>
					))}
				</ol>
			)}
			{data && data.length > 0 && (
				<p className="mt-5 text-xs leading-relaxed text-fg-muted">
					Counts include all relationship types. Multiple links may come from
					the same entity.
				</p>
			)}
			{updatedAt !== null && (
				<p className="mt-4 text-xs text-fg-dim">
					{online ? "Updated" : "Offline · last snapshot"}{" "}
					{new Intl.DateTimeFormat(undefined, {
						hour: "2-digit",
						minute: "2-digit",
						second: "2-digit",
					}).format(updatedAt)}
				</p>
			)}
		</section>
	);
}
