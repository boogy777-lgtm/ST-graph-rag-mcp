import { Moon, Radio, RefreshCw, Sun, Unplug } from "lucide-react";
import { type ReactElement, useEffect } from "react";
import { ActivityView } from "./ActivityView.js";
import { AnalyticsView } from "./AnalyticsView.js";
import type { Theme } from "./App.js";
import { ConnectionView } from "./ConnectionView.js";
import { GraphCanvas } from "./GraphCanvas.js";
import { ConnectionBadge } from "./StatusBar.js";
import type { SectionId, TelemetryEvent, WsConnectionState } from "./types.js";

const pages = {
	radar: {
		title: "Workspace activity",
		description: "Follow tool calls and inspect the events behind them.",
	},
	graph: {
		title: "Code graph",
		description: "Find a POU and explore how your Structured Text connects.",
	},
	analytics: {
		title: "Workspace overview",
		description:
			"Review the index, inspect relationships, and sync your project.",
	},
	settings: {
		title: "Connection",
		description: "Check the local server and the live telemetry connection.",
	},
} as const;

interface MainPanelProps {
	readonly active: SectionId;
	readonly events: readonly TelemetryEvent[];
	readonly connectionState: WsConnectionState;
	readonly workspace: string | null;
	readonly theme: Theme;
	readonly onToggleTheme: () => void;
	readonly onReconnect: () => void;
	readonly snapshotVersion?: number;
}

export function MainPanel({
	active,
	events,
	connectionState,
	workspace,
	theme,
	onToggleTheme,
	onReconnect,
	snapshotVersion = 0,
}: MainPanelProps): ReactElement {
	const page = pages[active];
	useEffect(() => {
		document.title = `${page.title} · ST Graph`;
	}, [page.title]);
	return (
		<main id="main-content" tabIndex={-1} className="main-panel">
			<header className="page-header">
				<div className="min-w-0">
					<h1 id="page-heading" tabIndex={-1}>
						{page.title}
					</h1>
					<p>{page.description}</p>
				</div>
				<div className="header-controls">
					<ConnectionBadge state={connectionState} />
					<button
						className="icon-button"
						type="button"
						onClick={onToggleTheme}
						aria-label={`Switch to ${theme === "dark" ? "light" : "dark"} theme`}
						title={`Switch to ${theme === "dark" ? "light" : "dark"} theme`}
					>
						{theme === "dark" ? (
							<Sun size={18} aria-hidden="true" />
						) : (
							<Moon size={18} aria-hidden="true" />
						)}
					</button>
				</div>
			</header>
			{connectionState.status !== "open" && (
				<div className="connection-banner" role="status">
					{connectionState.status === "connecting" ? (
						<Radio size={18} aria-hidden="true" />
					) : (
						<Unplug size={18} aria-hidden="true" />
					)}
					<div className="min-w-0 flex-1">
						<strong>
							{connectionState.status === "connecting"
								? "Connecting to the local server…"
								: "Live connection interrupted"}
						</strong>
						<span>
							{events.length > 0
								? "Showing previously received events. Updates resume after reconnecting."
								: "Keep your MCP client running. Check Connection if this continues."}
						</span>
					</div>
					<button
						type="button"
						className="button button-secondary"
						onClick={onReconnect}
					>
						<RefreshCw size={15} aria-hidden="true" />
						Reconnect
					</button>
				</div>
			)}
			<div className="page-body">
				{active === "radar" && (
					<ActivityView events={events} connectionState={connectionState} />
				)}
				{active === "graph" && (
					<GraphCanvas theme={theme} snapshotVersion={snapshotVersion} />
				)}
				{active === "analytics" && (
					<AnalyticsView
						events={events}
						connectionState={connectionState}
						snapshotVersion={snapshotVersion}
					/>
				)}
				{active === "settings" && (
					<ConnectionView
						state={connectionState}
						workspace={workspace}
						events={events}
						onReconnect={onReconnect}
					/>
				)}
			</div>
		</main>
	);
}
