import type { ReactElement } from "react";
import type { TelemetryEventKind } from "./types.js";

interface EventFilterProps {
	readonly counts: ReadonlyMap<TelemetryEventKind, number>;
	readonly visibleKinds: ReadonlySet<TelemetryEventKind>;
	readonly onToggle: (kind: TelemetryEventKind) => void;
	readonly onClear: () => void;
}

export function EventFilter({
	counts,
	visibleKinds,
	onToggle,
	onClear,
}: EventFilterProps): ReactElement {
	const total = Array.from(counts.values()).reduce(
		(sum, count) => sum + count,
		0,
	);
	const kinds = Array.from(new Set([...counts.keys(), ...visibleKinds])).sort();
	return (
		<fieldset className="min-w-0 border-0 p-0">
			<legend className="mb-2 text-xs font-medium text-fg-muted">
				Event types
			</legend>
			<div className="flex flex-wrap gap-2">
				<button
					type="button"
					onClick={onClear}
					aria-pressed={visibleKinds.size === 0}
					className={`min-h-9 rounded-lg border px-3 py-1.5 text-xs transition-colors ${visibleKinds.size === 0 ? "border-accent/50 bg-accent/10 text-accent" : "border-border bg-panel text-fg-muted hover:text-fg"}`}
				>
					All events{" "}
					<span className="ml-1.5 tabular-nums">{total.toLocaleString()}</span>
				</button>
				{kinds.map((kind) => (
					<button
						key={kind}
						type="button"
						onClick={() => onToggle(kind)}
						aria-pressed={visibleKinds.has(kind)}
						className={`min-h-9 max-w-full rounded-lg border px-3 py-1.5 text-xs transition-colors ${visibleKinds.has(kind) ? "border-accent/50 bg-accent/10 text-accent" : "border-border bg-panel text-fg-muted hover:border-border-strong hover:text-fg"}`}
					>
						<span className="break-all">{kind.replaceAll("_", " ")}</span>
						<span className="ml-1.5 tabular-nums">
							{(counts.get(kind) ?? 0).toLocaleString()}
						</span>
					</button>
				))}
			</div>
		</fieldset>
	);
}
