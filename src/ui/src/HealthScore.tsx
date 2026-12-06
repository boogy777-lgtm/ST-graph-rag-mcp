import { Network, RefreshCw } from "lucide-react";
import type { ReactElement } from "react";

export interface ConnectivityData {
	readonly totalNodes: number;
	readonly isolatedNodes: number;
	readonly fbCount: number;
	readonly prgCount: number;
}

interface HealthScoreProps {
	readonly data: ConnectivityData | null;
	readonly error: string | null;
	readonly loading: boolean;
	readonly online: boolean;
	readonly updatedAt: number | null;
	readonly onRetry: () => void;
}

export function HealthScore({
	data,
	error,
	loading,
	online,
	updatedAt,
	onRetry,
}: HealthScoreProps): ReactElement {
	const connected = data
		? Math.max(0, data.totalNodes - data.isolatedNodes)
		: 0;
	const percentage =
		data && data.totalNodes > 0
			? Math.round((connected / data.totalNodes) * 100)
			: null;
	return (
		<section
			className="surface min-w-0 p-5 sm:p-6"
			aria-labelledby="connectivity-heading"
			aria-busy={loading}
		>
			<div className="flex items-start justify-between gap-3">
				<div>
					<h2
						id="connectivity-heading"
						className="flex items-center gap-2 text-base font-semibold"
					>
						<Network size={18} aria-hidden="true" />
						Graph connectivity
					</h2>
					<p className="mt-1 text-sm text-fg-muted">
						POUs with at least one recorded relationship.
					</p>
				</div>
				<button
					type="button"
					className="icon-button shrink-0"
					aria-label="Refresh graph connectivity"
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
			{!data ? (
				<div className="empty-state min-h-44" role="status">
					{loading
						? "Loading graph connectivity…"
						: online
							? "No connectivity snapshot available."
							: "Connect to the server to load graph connectivity."}
				</div>
			) : percentage === null ? (
				<div className="empty-state min-h-44">
					<p className="font-medium text-fg">No POUs indexed</p>
					<p className="mt-2 text-sm text-fg-muted">
						Index the workspace to see how its program units are connected.
					</p>
				</div>
			) : (
				<div className="mt-6">
					<p>
						<span className="text-4xl font-semibold tabular-nums text-fg">
							{percentage}%
						</span>
						<span className="ml-2 text-sm text-fg-muted">connected</span>
					</p>
					<div
						className="mt-4 flex h-2 overflow-hidden rounded-full bg-panel-2"
						aria-hidden="true"
					>
						<div
							className="h-full rounded-full bg-accent"
							style={{ width: `${percentage}%` }}
						/>
					</div>
					<dl className="mt-5 grid grid-cols-2 gap-4 text-sm">
						<Metric label="Connected POUs" value={connected} />
						<Metric label="Without relationships" value={data.isolatedNodes} />
						<Metric label="Function blocks" value={data.fbCount} />
						<Metric label="Programs" value={data.prgCount} />
					</dl>
					<p className="mt-5 text-xs leading-relaxed text-fg-muted">
						A POU without recorded relationships can be intentional.
						Connectivity alone does not establish code quality.
					</p>
				</div>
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

function Metric({
	label,
	value,
}: {
	readonly label: string;
	readonly value: number;
}): ReactElement {
	return (
		<div>
			<dt className="text-fg-muted">{label}</dt>
			<dd className="mt-1 text-lg font-semibold tabular-nums">
				{new Intl.NumberFormat().format(value)}
			</dd>
		</div>
	);
}
