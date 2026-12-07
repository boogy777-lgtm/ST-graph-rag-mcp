import {
	CheckCircle2,
	Copy,
	FolderCode,
	RefreshCw,
	Server,
	Wifi,
} from "lucide-react";
import { type ReactElement, useEffect, useRef, useState } from "react";
import { connectionLabel } from "./StatusBar.js";
import {
	runtimeInfo,
	type TelemetryEvent,
	type WsConnectionState,
} from "./types.js";

export function ConnectionView({
	state,
	workspace,
	events,
	onReconnect,
}: {
	readonly state: WsConnectionState;
	readonly workspace: string | null;
	readonly events: readonly TelemetryEvent[];
	readonly onReconnect: () => void;
}): ReactElement {
	const [probe, setProbe] = useState<{
		status: "idle" | "loading" | "ok" | "error";
		message: string;
	}>({
		status: "idle",
		message: "Check whether the HTTP server is responding.",
	});
	const [copyStatus, setCopyStatus] = useState("");
	const controller = useRef<AbortController | null>(null);
	const wsEndpoint = `${location.protocol === "https:" ? "wss:" : "ws:"}//${location.host}/ws`;
	const runtime =
		[...events]
			.reverse()
			.map(runtimeInfo)
			.find((value) => value !== null) ?? null;
	useEffect(
		() => () => {
			controller.current?.abort();
			controller.current = null;
		},
		[],
	);

	const checkServer = async () => {
		controller.current?.abort();
		const request = new AbortController();
		controller.current = request;
		setProbe({ status: "loading", message: "Checking the server…" });
		const timeout = setTimeout(() => request.abort(), 8_000);
		try {
			const response = await fetch("/healthz", {
				signal: request.signal,
				cache: "no-store",
			});
			if (!response.ok)
				throw new Error(`The server returned HTTP ${response.status}.`);
			const data: unknown = await response.json();
			if (
				!data ||
				typeof data !== "object" ||
				!("ok" in data) ||
				data.ok !== true
			)
				throw new Error(
					"This address did not return a dashboard health response.",
				);
			if (controller.current === request)
				setProbe({
					status: "ok",
					message:
						"The HTTP server is responding. Telemetry status is shown separately above.",
				});
		} catch (error) {
			if (controller.current === request)
				setProbe({
					status: "error",
					message: `${request.signal.aborted ? "The server did not respond within 8 seconds." : error instanceof Error ? error.message : "The server could not be reached."} Check your MCP client and try again.`,
				});
		} finally {
			clearTimeout(timeout);
		}
	};

	const copyEndpoint = async () => {
		try {
			await navigator.clipboard.writeText(wsEndpoint);
			setCopyStatus("Endpoint copied.");
		} catch {
			setCopyStatus(
				"Copy unavailable. Select the endpoint text below to copy it.",
			);
		}
	};

	return (
		<div className="h-full overflow-y-auto p-4 sm:p-6 lg:p-8">
			<div className="mx-auto grid max-w-5xl gap-5 lg:grid-cols-[1.2fr_1fr]">
				<section className="surface p-5 sm:p-6">
					<h2 className="flex items-center gap-2 text-base font-semibold">
						<Wifi size={19} aria-hidden="true" />
						Live connection
					</h2>
					<dl className="connection-details mt-5">
						{runtime && (
							<>
								<div>
									<dt>Backend runtime</dt>
									<dd>
										{runtime.kind} · {runtime.version}
									</dd>
								</div>
								{runtime.build && (
									<>
										<div>
											<dt>Application version</dt>
											<dd>{runtime.build.applicationVersion}</dd>
										</div>
										<div>
											<dt>Build revision</dt>
											<dd className="font-mono break-all">
												{runtime.build.revision}
											</dd>
										</div>
										<div>
											<dt>Build target</dt>
											<dd className="font-mono break-all">
												{runtime.build.target}
											</dd>
										</div>
									</>
								)}
							</>
						)}
						<div>
							<dt>Telemetry</dt>
							<dd>{connectionLabel(state)}</dd>
						</div>
						<div>
							<dt>Dashboard address</dt>
							<dd>
								<a
									className="text-accent underline underline-offset-4"
									href={location.origin}
								>
									{location.origin}
								</a>
							</dd>
						</div>
						<div>
							<dt>WebSocket endpoint</dt>
							<dd className="font-mono" translate="no">
								{wsEndpoint}
							</dd>
						</div>
						<div>
							<dt>Buffered events</dt>
							<dd>
								{new Intl.NumberFormat().format(events.length)} of 1,000 maximum
							</dd>
						</div>
						{state.status === "open" && (
							<div>
								<dt>Connected since</dt>
								<dd>
									{new Intl.DateTimeFormat(undefined, {
										dateStyle: "medium",
										timeStyle: "medium",
									}).format(state.since)}
								</dd>
							</div>
						)}
						{state.status === "closed" && (
							<div>
								<dt>Last disconnect</dt>
								<dd>
									Code {state.code}
									{state.reason ? `: ${state.reason}` : ""}
								</dd>
							</div>
						)}
						{state.status === "error" && (
							<div>
								<dt>Connection error</dt>
								<dd className="text-danger">{state.message}</dd>
							</div>
						)}
					</dl>
					<div className="mt-5 flex flex-wrap gap-2">
						<button
							className="button button-secondary"
							type="button"
							onClick={onReconnect}
						>
							<RefreshCw size={16} aria-hidden="true" />
							Reconnect telemetry
						</button>
						<button
							className="button button-secondary"
							type="button"
							onClick={copyEndpoint}
						>
							<Copy size={16} aria-hidden="true" />
							Copy endpoint
						</button>
					</div>
					<p className="mt-3 text-sm text-fg-muted" role="status">
						{copyStatus}
					</p>
				</section>
				<section className="surface p-5 sm:p-6">
					<h2 className="flex items-center gap-2 text-base font-semibold">
						<Server size={19} aria-hidden="true" />
						Server check
					</h2>
					<p className="mt-3 text-sm leading-relaxed text-fg-muted">
						The dashboard and telemetry are served by the local MCP process.
						Keep that process running while using this page.
					</p>
					<button
						className="button button-primary mt-5"
						type="button"
						disabled={probe.status === "loading"}
						onClick={checkServer}
					>
						{probe.status === "ok" ? (
							<CheckCircle2 size={16} aria-hidden="true" />
						) : (
							<RefreshCw size={16} aria-hidden="true" />
						)}
						{probe.status === "loading" ? "Checking…" : "Check server"}
					</button>
					<p
						className={`mt-4 text-sm leading-relaxed ${probe.status === "error" ? "text-danger" : probe.status === "ok" ? "text-success" : "text-fg-muted"}`}
						role="status"
					>
						{probe.message}
					</p>
				</section>
				<section className="surface p-5 sm:p-6 lg:col-span-2">
					<h2 className="flex items-center gap-2 text-base font-semibold">
						<FolderCode size={19} aria-hidden="true" />
						Workspace context
					</h2>
					<p className="mt-3 text-sm text-fg-muted">
						{workspace
							? "Last workspace reported in the received telemetry:"
							: "No workspace has been reported in this browser session."}
					</p>
					{workspace && (
						<p
							className="mt-3 break-all rounded-lg bg-panel-2 p-3 font-mono text-sm"
							translate="no"
						>
							{workspace}
						</p>
					)}
					<p className="mt-4 max-w-3xl text-sm leading-relaxed text-fg-muted">
						Open your Structured Text project in the MCP client and run the{" "}
						<code className="text-fg">index</code> tool. Once a workspace is
						active, use Workspace to sync the index and Code graph to explore
						its POUs.
					</p>
					<a className="button button-secondary mt-4" href="#analytics">
						Open workspace overview
					</a>
				</section>
			</div>
		</div>
	);
}
