import type { ReactElement } from "react";
import type { WsConnectionState } from "./types.js";

export function connectionLabel(state: WsConnectionState): string {
	switch (state.status) {
		case "open":
			return "Live";
		case "connecting":
			return "Connecting";
		case "closed":
			return "Disconnected";
		case "error":
			return "Connection error";
	}
}

export function ConnectionBadge({
	state,
}: {
	readonly state: WsConnectionState;
}): ReactElement {
	return (
		<span
			role="status"
			className={`connection-badge ${state.status === "open" ? "is-live" : "is-offline"}`}
		>
			<span className="status-dot" aria-hidden="true" />
			{connectionLabel(state)}
		</span>
	);
}

export function StatusBar({
	state,
	eventCount,
	lastEventAt,
}: {
	readonly state: WsConnectionState;
	readonly eventCount: number;
	readonly lastEventAt: number | null;
}): ReactElement {
	return (
		<footer className="status-bar">
			<span>
				{state.status === "open" ? "Live telemetry" : "Waiting for telemetry"}
				<span className="status-bar-detail"> from your MCP server</span>
			</span>
			<span className="flex min-w-0 items-center gap-4">
				{lastEventAt !== null && (
					<span className="status-bar-detail">
						Last event{" "}
						<time dateTime={new Date(lastEventAt).toISOString()}>
							{new Intl.DateTimeFormat(undefined, {
								hour: "2-digit",
								minute: "2-digit",
								second: "2-digit",
							}).format(lastEventAt)}
						</time>
					</span>
				)}
				<span title="Up to 1,000 recent events are retained in this browser">
					{new Intl.NumberFormat().format(eventCount)} buffered
				</span>
			</span>
		</footer>
	);
}
