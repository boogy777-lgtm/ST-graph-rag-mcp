import { Component, type ReactNode, StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { App } from "./App.js";
import "./index.css";

class ErrorBoundary extends Component<
	{ children: ReactNode },
	{ error: Error | null }
> {
	constructor(props: { children: ReactNode }) {
		super(props);
		this.state = { error: null };
	}
	static getDerivedStateFromError(error: Error) {
		return { error };
	}
	render() {
		if (this.state.error)
			return (
				<main className="flex min-h-full items-center justify-center bg-bg p-6 text-fg">
					<div className="surface w-full max-w-xl p-6 sm:p-8">
						<h1 className="text-xl font-semibold">
							The dashboard could not render
						</h1>
						<p className="mt-3 text-sm text-fg-muted">
							Reload this page to reconnect to your workspace. If this happens
							again, include the error details when reporting the issue.
						</p>
						<button
							className="button button-primary mt-5"
							type="button"
							onClick={() => location.reload()}
						>
							Reload dashboard
						</button>
						<details className="mt-6 border-t border-border pt-4">
							<summary className="cursor-pointer text-sm text-fg-muted">
								Error details
							</summary>
							<pre className="mt-3 max-h-80 overflow-auto whitespace-pre-wrap break-all rounded-lg bg-panel-2 p-4 text-xs text-fg-muted">
								{this.state.error.stack ?? this.state.error.message}
							</pre>
						</details>
					</div>
				</main>
			);
		return this.props.children;
	}
}

const container = document.getElementById("root");
if (container === null)
	throw new Error("Root container #root not found in index.html");
createRoot(container).render(
	<StrictMode>
		<ErrorBoundary>
			<App />
		</ErrorBoundary>
	</StrictMode>,
);
