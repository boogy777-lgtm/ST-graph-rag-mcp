import {
	type ReactElement,
	useCallback,
	useEffect,
	useLayoutEffect,
	useMemo,
	useRef,
	useState,
	useSyncExternalStore,
} from "react";
import { MainPanel } from "./MainPanel.js";
import { Sidebar } from "./Sidebar.js";
import { StatusBar } from "./StatusBar.js";
import type { SectionId, TelemetryEvent, WsConnectionState } from "./types.js";
import { WsClient } from "./ws-client.js";

export type Theme = "light" | "dark";

function readSection(): SectionId {
	const section = window.location.hash.slice(1);
	return section === "graph" ||
		section === "analytics" ||
		section === "settings"
		? section
		: "radar";
}

function readTheme(): Theme {
	try {
		const saved = localStorage.getItem("st-graph-theme");
		if (saved === "light" || saved === "dark") return saved;
	} catch {}
	return window.matchMedia("(prefers-color-scheme: light)").matches
		? "light"
		: "dark";
}

export function App(): ReactElement {
	const [active, setActive] = useState<SectionId>(readSection);
	const [theme, setTheme] = useState<Theme>(readTheme);
	const [client] = useState(() => new WsClient());
	const previousSection = useRef(active);
	const state = useWsState(client);
	const events = useWsEvents(client);
	const snapshotVersion = useSyncExternalStore(
		useCallback(
			(listener: () => void) => client.subscribeSync(listener),
			[client],
		),
		() => client.snapshotVersion,
		() => client.snapshotVersion,
	);
	const workspace = useMemo(() => observedWorkspace(events), [events]);

	useEffect(() => {
		client.connect();
		return () => client.close();
	}, [client]);

	useEffect(() => {
		const navigate = () => setActive(readSection());
		window.addEventListener("hashchange", navigate);
		window.addEventListener("popstate", navigate);
		return () => {
			window.removeEventListener("hashchange", navigate);
			window.removeEventListener("popstate", navigate);
		};
	}, []);

	useEffect(() => {
		if (previousSection.current !== active) {
			document.getElementById("page-heading")?.focus({ preventScroll: true });
			previousSection.current = active;
		}
	}, [active]);

	useLayoutEffect(() => {
		document.documentElement.dataset.theme = theme;
		document
			.querySelector('meta[name="theme-color"]')
			?.setAttribute("content", theme === "dark" ? "#111b29" : "#f3f6fa");
		try {
			localStorage.setItem("st-graph-theme", theme);
		} catch {}
	}, [theme]);

	return (
		<div className="app-shell">
			<button
				type="button"
				className="skip-link"
				onClick={() => {
					document.getElementById("main-content")?.focus();
				}}
			>
				Skip to content
			</button>
			<Sidebar active={active} workspace={workspace} />
			<div className="workspace-region">
				{client.lastGap && (
					<p
						className="border-b border-warning/40 bg-warning/10 px-4 py-2 text-sm text-warning"
						role="status"
					>
						Some telemetry events were not retained. The workspace snapshot has
						been requested again.
					</p>
				)}
				<MainPanel
					active={active}
					events={events}
					connectionState={state}
					workspace={workspace}
					theme={theme}
					onToggleTheme={() => setTheme(theme === "dark" ? "light" : "dark")}
					onReconnect={() => client.reconnect()}
					snapshotVersion={snapshotVersion}
				/>
				<StatusBar
					state={state}
					eventCount={events.length}
					lastEventAt={events.at(-1)?.ts ?? null}
				/>
			</div>
		</div>
	);
}

function observedWorkspace(events: readonly TelemetryEvent[]): string | null {
	for (let i = events.length - 1; i >= 0; i--) {
		const workspace = events[i]?.workspace;
		if (typeof workspace === "string" && workspace.trim()) return workspace;
	}
	return null;
}

function useWsState(client: WsClient): WsConnectionState {
	return useSyncExternalStore(
		useCallback(
			(listener: () => void) => client.subscribeState(listener),
			[client],
		),
		() => client.state,
		() => client.state,
	);
}

function useWsEvents(client: WsClient): readonly TelemetryEvent[] {
	return useSyncExternalStore(
		useCallback(
			(listener: () => void) => client.subscribeEvents(listener),
			[client],
		),
		() => client.events,
		() => client.events,
	);
}
