import {
	Activity,
	FolderCode,
	Network,
	PanelsTopLeft,
	PlugZap,
} from "lucide-react";
import type { ReactElement } from "react";
import type { SectionId } from "./types.js";

const sections = [
	{ id: "radar", label: "Activity", hint: "Calls & events", icon: Activity },
	{
		id: "graph",
		label: "Code graph",
		hint: "Explore relationships",
		icon: Network,
	},
	{
		id: "analytics",
		label: "Workspace",
		hint: "Index & insights",
		icon: PanelsTopLeft,
	},
	{
		id: "settings",
		label: "Connection",
		hint: "Status & diagnostics",
		icon: PlugZap,
	},
] as const;

export function Sidebar({
	active,
	workspace,
}: {
	readonly active: SectionId;
	readonly workspace: string | null;
}): ReactElement {
	const workspaceName = workspace?.split(/[\\/]/).filter(Boolean).at(-1);
	return (
		<aside className="sidebar">
			<a className="brand" href="#radar" aria-label="ST Graph, activity">
				<span className="brand-mark">
					<Network size={24} strokeWidth={1.6} aria-hidden="true" />
				</span>
				<span className="brand-copy">
					<strong>ST Graph</strong>
					<span>Structured Text explorer</span>
				</span>
			</a>
			<nav className="sidebar-nav" aria-label="Dashboard">
				{sections.map(({ id, label, hint, icon: Icon }) => (
					<a
						key={id}
						href={`#${id}`}
						className="sidebar-link"
						aria-current={active === id ? "page" : undefined}
						aria-label={label}
						title={label}
					>
						<Icon size={20} strokeWidth={1.7} aria-hidden="true" />
						<span className="nav-copy">
							<span>{label}</span>
							<small>{hint}</small>
						</span>
					</a>
				))}
			</nav>
			<div className="sidebar-workspace">
				<FolderCode size={18} aria-hidden="true" />
				<div className="min-w-0">
					<span className="block text-xs text-fg-muted">
						Observed workspace
					</span>
					<span
						className="mt-1 block truncate text-sm font-medium"
						title={workspace ?? undefined}
						translate="no"
					>
						{workspaceName ?? "Waiting for a project"}
					</span>
				</div>
			</div>
		</aside>
	);
}
