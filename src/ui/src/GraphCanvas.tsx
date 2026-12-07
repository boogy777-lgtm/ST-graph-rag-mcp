import {
	Background,
	Controls,
	Handle,
	type NodeProps,
	Position,
	ReactFlow,
	type ReactFlowInstance,
	ReactFlowProvider,
} from "@xyflow/react";
import {
	Box,
	Check,
	Copy,
	List,
	Network,
	RefreshCw,
	Search,
	X,
} from "lucide-react";
import { type ReactElement, useEffect, useMemo, useState } from "react";
import "@xyflow/react/dist/style.css";
import {
	type PouEdge,
	type PouNode,
	useGraphStore,
} from "./stores/graphStore.js";

const NODE_TYPES = Object.freeze({ pou: EntityNode });
const PAGE_SIZE = 25;
type GraphView = "graph" | "list";
interface GraphFilters {
	query: string;
	type: string;
	view: GraphView;
}

export function GraphCanvas({
	theme = "dark",
	snapshotVersion = 0,
}: {
	theme?: "light" | "dark";
	snapshotVersion?: number;
}): ReactElement {
	return (
		<ReactFlowProvider>
			<GraphExplorer theme={theme} snapshotVersion={snapshotVersion} />
		</ReactFlowProvider>
	);
}

function GraphExplorer({
	theme,
	snapshotVersion,
}: {
	theme: "light" | "dark";
	snapshotVersion: number;
}): ReactElement {
	const graph = useGraphStore();
	const [filters, setFilters] = useState(readFilters);
	const [page, setPage] = useState(0);
	const [flow, setFlow] = useState<ReactFlowInstance<PouNode, PouEdge> | null>(
		null,
	);
	const { fetchGraph, cancelFetch } = graph;

	useEffect(() => {
		void fetchGraph(snapshotVersion);
		const interval = setInterval(() => {
			if (!document.hidden) void fetchGraph(snapshotVersion);
		}, 10_000);
		return () => {
			clearInterval(interval);
			cancelFetch();
		};
	}, [fetchGraph, cancelFetch, snapshotVersion]);
	useEffect(() => {
		const sync = () => {
			setFilters(readFilters());
			setPage(0);
		};
		window.addEventListener("popstate", sync);
		return () => window.removeEventListener("popstate", sync);
	}, []);

	const updateFilters = (next: Partial<GraphFilters>) => {
		const value = { ...filters, ...next };
		setFilters(value);
		setPage(0);
		const url = new URL(window.location.href);
		for (const [name, content] of [
			["graphQuery", value.query],
			["graphType", value.type === "all" ? "" : value.type],
			["graphView", value.view],
		]) {
			if (content) url.searchParams.set(name, content);
			else url.searchParams.delete(name);
		}
		window.history.replaceState(window.history.state, "", url);
	};
	const typeCounts = useMemo(() => {
		const counts = new Map<string, number>();
		for (const node of graph.nodes)
			counts.set(node.data.type, (counts.get(node.data.type) ?? 0) + 1);
		return [...counts.entries()].sort(([a], [b]) => a.localeCompare(b));
	}, [graph.nodes]);
	const nodes = useMemo(() => {
		const query = filters.query.trim().toLocaleLowerCase();
		return graph.nodes.filter(
			(node) =>
				(filters.type === "all" || node.data.type === filters.type) &&
				(!query ||
					`${node.data.label} ${node.id}`.toLocaleLowerCase().includes(query)),
		);
	}, [graph.nodes, filters.query, filters.type]);
	const edges = useMemo(() => {
		const ids = new Set(nodes.map((node) => node.id));
		return graph.edges.filter(
			(edge) => ids.has(edge.source) && ids.has(edge.target),
		);
	}, [graph.edges, nodes]);
	const degree = useMemo(() => {
		const counts = new Map<string, { incoming: number; outgoing: number }>();
		for (const node of graph.nodes)
			counts.set(node.id, { incoming: 0, outgoing: 0 });
		for (const edge of graph.edges) {
			const source = counts.get(edge.source);
			const target = counts.get(edge.target);
			if (source) source.outgoing++;
			if (target) target.incoming++;
		}
		return counts;
	}, [graph.nodes, graph.edges]);
	const selected =
		graph.nodes.find((node) => node.id === graph.selectedId) ?? null;
	const hasFilters = filters.query.length > 0 || filters.type !== "all";
	const pageCount = Math.max(1, Math.ceil(nodes.length / PAGE_SIZE));
	const currentPage = Math.min(page, pageCount - 1);
	const selectEntity = (id: string) => {
		graph.selectNode(id);
		if (!nodes.some((node) => node.id === id))
			updateFilters({ query: "", type: "all" });
		if (filters.view === "graph")
			requestAnimationFrame(() => {
				void flow?.fitView({ nodes: [{ id }], maxZoom: 1.2, padding: 0.6 });
			});
		else
			requestAnimationFrame(() => {
				const inspector = document.getElementById("graph-entity-details");
				inspector?.focus({ preventScroll: true });
				if (window.matchMedia("(max-width: 1023px)").matches)
					inspector?.scrollIntoView({ block: "nearest" });
			});
	};

	return (
		<section
			className="flex h-full min-h-0 flex-col overflow-y-auto"
			aria-label="Code graph explorer"
		>
			<div className="shrink-0 border-b border-border bg-panel/40 p-4 sm:px-6">
				<div className="mb-3 flex flex-wrap items-center justify-between gap-2 sm:mb-4 sm:items-start sm:gap-3">
					<div>
						<h2 className="text-base font-semibold text-fg">Graph explorer</h2>
						<p className="mt-1 hidden text-sm text-fg-muted sm:block">
							Find an entity, follow its relationships, and inspect its
							connections.
						</p>
					</div>
					<button
						className="button button-secondary"
						type="button"
						aria-label={graph.refreshing ? "Refreshing graph" : "Refresh graph"}
						onClick={() => void fetchGraph()}
						disabled={graph.refreshing}
					>
						<RefreshCw size={16} aria-hidden="true" />
						{graph.refreshing ? (
							"Refreshing…"
						) : (
							<>
								<span className="sm:hidden">Refresh</span>
								<span className="hidden sm:inline">Refresh graph</span>
							</>
						)}
					</button>
				</div>
				<div className="grid grid-cols-[minmax(0,1fr)_auto] items-end gap-3 sm:flex sm:flex-wrap">
					<div className="col-span-2 min-w-0 sm:flex-[2_1_220px]">
						<label className="field-label" htmlFor="graph-search">
							Find an entity
						</label>
						<div className="relative">
							<Search
								size={16}
								className="pointer-events-none absolute left-3 top-1/2 -translate-y-1/2 text-fg-muted"
								aria-hidden="true"
							/>
							<input
								id="graph-search"
								name="graphQuery"
								className="field-input w-full !pl-9"
								type="search"
								value={filters.query}
								onChange={(event) =>
									updateFilters({ query: event.target.value })
								}
								placeholder="Name or entity ID…"
								autoComplete="off"
								spellCheck={false}
							/>
						</div>
					</div>
					<div className="min-w-0 sm:flex-[1_1_160px]">
						<label className="field-label" htmlFor="graph-type">
							Entity type
						</label>
						<select
							id="graph-type"
							name="graphType"
							className="field-input w-full"
							value={filters.type}
							onChange={(event) => updateFilters({ type: event.target.value })}
						>
							<option value="all">All types</option>
							{filters.type !== "all" &&
								!typeCounts.some(([type]) => type === filters.type) && (
									<option value={filters.type}>{typeName(filters.type)}</option>
								)}
							{typeCounts.map(([type, count]) => (
								<option key={type} value={type}>
									{typeName(type)} ({count.toLocaleString()})
								</option>
							))}
						</select>
					</div>
					<fieldset className="flex min-w-0 rounded-lg border border-border p-1">
						<legend className="sr-only">Graph display</legend>
						<button
							type="button"
							aria-pressed={filters.view === "graph"}
							className={`button !gap-1 !px-2 sm:!px-3 ${filters.view === "graph" ? "button-primary" : "button-secondary"}`}
							onClick={() => updateFilters({ view: "graph" })}
						>
							<Network size={16} aria-hidden="true" />
							Graph
						</button>
						<button
							type="button"
							aria-pressed={filters.view === "list"}
							className={`button !gap-1 !px-2 sm:!px-3 ${filters.view === "list" ? "button-primary" : "button-secondary"}`}
							onClick={() => updateFilters({ view: "list" })}
						>
							<List size={16} aria-hidden="true" />
							List
						</button>
					</fieldset>
				</div>
				<div className="mt-3 flex flex-wrap items-center justify-between gap-2 text-xs text-fg-muted">
					<p aria-live="polite">
						{nodes.length.toLocaleString()} of{" "}
						{graph.nodes.length.toLocaleString()} entities ·{" "}
						{edges.length.toLocaleString()} visible relationships{" "}
						{hasFilters && (
							<button
								type="button"
								className="ml-2 min-h-11 rounded px-2 sm:min-h-8 font-medium text-accent hover:underline"
								onClick={() => updateFilters({ query: "", type: "all" })}
							>
								Clear filters
							</button>
						)}
					</p>
					{graph.lastUpdated !== null && (
						<span>
							Updated{" "}
							<time dateTime={new Date(graph.lastUpdated).toISOString()}>
								{new Intl.DateTimeFormat(undefined, {
									hour: "2-digit",
									minute: "2-digit",
									second: "2-digit",
								}).format(graph.lastUpdated)}
							</time>{" "}
							· every 10 seconds
						</span>
					)}
				</div>
			</div>

			{graph.error && graph.nodes.length > 0 && (
				<div
					role="status"
					className="notice notice-warning mx-4 mt-4 flex shrink-0 flex-wrap items-center justify-between gap-3"
				>
					<p>Showing the last successful snapshot. {graph.error}</p>
					<button
						type="button"
						className="button button-secondary"
						disabled={graph.refreshing}
						onClick={() => void fetchGraph()}
					>
						Retry
					</button>
				</div>
			)}

			{graph.nodes.length === 0 ? (
				<GraphState
					status={graph.status}
					error={graph.error}
					refreshing={graph.refreshing}
					retry={() => void fetchGraph()}
				/>
			) : (
				<div className="grid min-h-[380px] flex-none grid-cols-1 gap-4 p-4 lg:flex-1 lg:grid-cols-[minmax(0,1fr)_290px] lg:overflow-hidden">
					<div
						className={`surface flex min-h-[360px] min-w-0 flex-col overflow-hidden lg:min-h-0 ${filters.view === "list" ? "max-h-[60vh] lg:max-h-none" : ""}`}
					>
						{nodes.length === 0 ? (
							<div className="empty-state flex flex-1 flex-col items-center justify-center p-8 text-center">
								<Search
									size={28}
									className="mb-3 text-fg-muted"
									aria-hidden="true"
								/>
								<h3 className="font-semibold">No matching entities</h3>
								<p className="mt-2 text-sm text-fg-muted">
									Try a shorter name or choose another entity type.
								</p>
								<button
									type="button"
									className="button button-secondary mt-4"
									onClick={() => updateFilters({ query: "", type: "all" })}
								>
									Clear filters
								</button>
							</div>
						) : filters.view === "graph" ? (
							<>
								<div className="flex flex-wrap items-center justify-between gap-2 border-b border-border px-4 py-2 text-xs text-fg-muted">
									<span>Drag to arrange · select a node to inspect</span>
									<button
										type="button"
										className="min-h-11 rounded px-2 sm:min-h-8 text-accent hover:underline"
										onClick={() => {
											graph.resetLayout();
											requestAnimationFrame(() => {
												void flow?.fitView({ padding: 0.25 });
											});
										}}
									>
										Reset layout
									</button>
								</div>
								<div className="h-[55vh] min-h-[320px] flex-1 lg:h-auto lg:min-h-0">
									<ReactFlow<PouNode, PouEdge>
										nodes={nodes}
										edges={edges}
										nodeTypes={NODE_TYPES}
										onNodesChange={graph.onNodesChange}
										onEdgesChange={graph.onEdgesChange}
										onNodeClick={(_, node) => graph.selectNode(node.id)}
										onPaneClick={() => graph.selectNode(null)}
										onInit={setFlow}
										fitView
										fitViewOptions={
											selected && nodes.some((node) => node.id === selected.id)
												? {
														nodes: [{ id: selected.id }],
														padding: 0.6,
														maxZoom: 1.2,
													}
												: { padding: 0.25 }
										}
										colorMode={theme}
										minZoom={0.05}
										maxZoom={2}
										nodesConnectable={false}
										edgesReconnectable={false}
										edgesFocusable={false}
										deleteKeyCode={null}
										aria-label="POU dependency graph. Use the List view for a text alternative."
									>
										<Background
											gap={24}
											size={1}
											color="var(--color-border-strong)"
										/>
										<Controls showInteractive={false} />
									</ReactFlow>
								</div>
							</>
						) : (
							<>
								<ul
									className="min-h-0 flex-1 divide-y divide-border overflow-y-auto"
									aria-label="Indexed entities"
								>
									{nodes
										.slice(
											currentPage * PAGE_SIZE,
											(currentPage + 1) * PAGE_SIZE,
										)
										.map((node) => (
											<li key={node.id}>
												<button
													type="button"
													aria-pressed={selected?.id === node.id}
													onClick={() => selectEntity(node.id)}
													className={`flex w-full min-w-0 items-center gap-3 p-4 text-left transition-colors hover:bg-panel-2 ${selected?.id === node.id ? "bg-accent/10" : ""}`}
												>
													<Box
														size={18}
														className="shrink-0 text-accent"
														aria-hidden="true"
													/>
													<span className="min-w-0 flex-1">
														<span
															className="block truncate font-mono text-sm text-fg"
															title={node.data.label}
															translate="no"
														>
															{node.data.label}
														</span>
														<span className="mt-1 block text-xs text-fg-muted">
															{typeName(node.data.type)} ·{" "}
															{degree.get(node.id)?.incoming ?? 0} in /{" "}
															{degree.get(node.id)?.outgoing ?? 0} out
														</span>
													</span>
													<span className="text-xs font-medium text-accent">
														Inspect
													</span>
												</button>
											</li>
										))}
								</ul>
								{pageCount > 1 && (
									<div className="flex items-center justify-between gap-2 border-t border-border p-3">
										<button
											className="button button-secondary"
											type="button"
											disabled={currentPage === 0}
											onClick={() => setPage(currentPage - 1)}
										>
											Previous
										</button>
										<span className="text-xs text-fg-muted" aria-live="polite">
											{currentPage + 1} / {pageCount}
										</span>
										<button
											className="button button-secondary"
											type="button"
											disabled={currentPage === pageCount - 1}
											onClick={() => setPage(currentPage + 1)}
										>
											Next
										</button>
									</div>
								)}
							</>
						)}
						<div className="border-t border-border p-3">
							<ul
								className="flex flex-wrap gap-x-4 gap-y-2 text-xs text-fg-muted"
								aria-label="Entity types"
							>
								{typeCounts.map(([type, count]) => (
									<li key={type} className="flex items-center gap-1.5">
										<span
											className="size-2 rounded-full"
											style={{ backgroundColor: typeColor(type) }}
											aria-hidden="true"
										/>
										{typeName(type)}{" "}
										<span className="font-mono">{count.toLocaleString()}</span>
									</li>
								))}
							</ul>
							{graph.omittedEdges > 0 && (
								<p className="mt-2 text-xs text-fg-muted">
									{graph.omittedEdges.toLocaleString()} relationships point
									outside this POU-only view.
								</p>
							)}
						</div>
					</div>
					<EntityInspector
						key={selected?.id ?? "empty"}
						node={selected}
						nodes={graph.nodes}
						edges={graph.edges}
						select={selectEntity}
						clear={() => {
							graph.selectNode(null);
							requestAnimationFrame(() =>
								document
									.getElementById("graph-entity-details")
									?.focus({ preventScroll: true }),
							);
						}}
						showGraph={() =>
							updateFilters({
								view: "graph",
								...(selected && !nodes.some((node) => node.id === selected.id)
									? { query: "", type: "all" }
									: {}),
							})
						}
						showList={() => updateFilters({ view: "list" })}
					/>
				</div>
			)}
		</section>
	);
}

function EntityNode({ data, selected }: NodeProps<PouNode>): ReactElement {
	return (
		<div
			className={`w-[220px] rounded-lg border bg-panel px-4 py-3 shadow-sm ${selected ? "border-accent ring-2 ring-accent/30" : "border-border-strong"}`}
			style={{ borderLeftWidth: 4, borderLeftColor: typeColor(data.type) }}
		>
			<Handle type="target" position={Position.Left} isConnectable={false} />
			<p className="text-xs text-fg-muted">{typeName(data.type)}</p>
			<p
				className="mt-1 truncate font-mono text-sm font-medium text-fg"
				title={data.label}
				translate="no"
			>
				{data.label}
			</p>
			<Handle type="source" position={Position.Right} isConnectable={false} />
		</div>
	);
}

function GraphState({
	status,
	error,
	refreshing,
	retry,
}: {
	status: string;
	error: string | null;
	refreshing: boolean;
	retry: () => void;
}): ReactElement {
	const loading = status === "loading" || status === "idle";
	const title = loading
		? "Loading the graph…"
		: status === "no-workspace"
			? "Connect a workspace to begin"
			: status === "error"
				? "The graph is unavailable"
				: "No indexed entities yet";
	const description = loading
		? "Reading the current workspace snapshot."
		: status === "no-workspace"
			? "Open a workspace in your MCP client and run the index tool. Its entities and relationships will appear here."
			: status === "error"
				? (error ?? "Check that the MCP server is running, then try again.")
				: "Run the index tool on your Structured Text sources to build the first graph.";
	return (
		<div
			className="empty-state flex min-h-0 flex-1 flex-col items-center justify-center overflow-y-auto p-8 text-center"
			role={status === "error" ? "alert" : "status"}
		>
			<Network size={36} className="mb-4 text-accent" aria-hidden="true" />
			<h3 className="text-lg font-semibold text-fg">{title}</h3>
			<p className="mt-2 max-w-md text-sm leading-relaxed text-fg-muted">
				{description}
			</p>
			{status === "error" && (
				<p className="text-sm text-fg-muted">
					Keep the MCP server running and a workspace open, then retry.
				</p>
			)}
			{!loading && (
				<button
					type="button"
					className="button button-secondary mt-5"
					disabled={refreshing}
					onClick={retry}
				>
					Try again
				</button>
			)}
		</div>
	);
}

function EntityInspector({
	node,
	nodes,
	edges,
	select,
	clear,
	showGraph,
	showList,
}: {
	node: PouNode | null;
	nodes: PouNode[];
	edges: PouEdge[];
	select: (id: string) => void;
	clear: () => void;
	showGraph: () => void;
	showList: () => void;
}): ReactElement {
	const [copyState, setCopyState] = useState("");
	const nodeMap = useMemo(
		() => new Map(nodes.map((item) => [item.id, item])),
		[nodes],
	);
	const incoming = edges.filter((edge) => edge.target === node?.id);
	const outgoing = edges.filter((edge) => edge.source === node?.id);
	const copyId = async () => {
		if (!node) return;
		try {
			await navigator.clipboard.writeText(node.id);
			setCopyState("Entity ID copied.");
		} catch {
			setCopyState("Copy unavailable. Select the identifier below to copy it.");
		}
	};
	return (
		<aside
			id="graph-entity-details"
			tabIndex={-1}
			className="surface min-w-0 p-4 lg:overflow-y-auto"
			aria-label="Entity inspector"
		>
			<div className="mb-4 flex items-center justify-between gap-2">
				<h3 className="text-sm font-semibold text-fg">Entity details</h3>
				{node && (
					<button
						type="button"
						className="icon-button"
						onClick={clear}
						aria-label="Clear selected entity"
					>
						<X size={16} aria-hidden="true" />
					</button>
				)}
			</div>
			{node === null ? (
				<div className="py-6 text-center">
					<Box
						size={30}
						className="mx-auto mb-4 text-fg-muted"
						aria-hidden="true"
					/>
					<p className="font-medium text-fg">Select an entity</p>
					<p className="mt-2 text-sm leading-relaxed text-fg-muted">
						Choose a node or use the list to inspect its identifier and
						connections.
					</p>
					<button
						type="button"
						className="button button-secondary mt-4"
						onClick={showList}
					>
						Open entity list
					</button>
				</div>
			) : (
				<>
					<p className="text-xs font-medium text-accent">
						{typeName(node.data.type)}
					</p>
					<h4
						className="mt-2 break-all font-mono text-base font-semibold text-fg"
						translate="no"
					>
						{node.data.label}
					</h4>
					<div className="mt-4 rounded-lg border border-border bg-bg p-3">
						<div className="mb-2 flex items-center justify-between gap-2">
							<span className="text-xs text-fg-muted">Entity ID</span>
							<button
								type="button"
								className="icon-button"
								onClick={() => void copyId()}
								aria-label="Copy entity ID"
							>
								{copyState === "Entity ID copied." ? (
									<Check size={14} aria-hidden="true" />
								) : (
									<Copy size={14} aria-hidden="true" />
								)}
							</button>
						</div>
						<code
							className="block select-all break-all text-xs text-fg"
							translate="no"
						>
							{node.id}
						</code>
					</div>
					<p role="status" className="mt-2 text-xs text-fg-muted">
						{copyState}
					</p>
					<dl className="mt-4 grid grid-cols-2 gap-3">
						<div>
							<dt className="text-xs text-fg-muted">Inbound</dt>
							<dd className="mt-1 font-mono text-xl text-fg">
								{incoming.length.toLocaleString()}
							</dd>
						</div>
						<div>
							<dt className="text-xs text-fg-muted">Outbound</dt>
							<dd className="mt-1 font-mono text-xl text-fg">
								{outgoing.length.toLocaleString()}
							</dd>
						</div>
					</dl>
					<button
						type="button"
						className="button button-secondary mt-4 w-full"
						onClick={showGraph}
					>
						<Network size={16} aria-hidden="true" />
						Show on graph
					</button>
					{incoming.length === 0 && outgoing.length === 0 ? (
						<p className="mt-5 text-sm text-fg-muted">
							No connections to other indexed POUs. This may be an entry point
							or a standalone entity.
						</p>
					) : (
						<div className="mt-5 space-y-4">
							<RelationshipList
								title="Incoming relationships"
								edges={incoming}
								direction="source"
								nodeMap={nodeMap}
								select={select}
							/>
							<RelationshipList
								title="Outgoing relationships"
								edges={outgoing}
								direction="target"
								nodeMap={nodeMap}
								select={select}
							/>
						</div>
					)}
				</>
			)}
		</aside>
	);
}

function RelationshipList({
	title,
	edges,
	direction,
	nodeMap,
	select,
}: {
	title: string;
	edges: PouEdge[];
	direction: "source" | "target";
	nodeMap: Map<string, PouNode>;
	select: (id: string) => void;
}): ReactElement | null {
	const [expanded, setExpanded] = useState(false);
	if (edges.length === 0) return null;
	const visible = expanded ? edges : edges.slice(0, 10);
	return (
		<section>
			<h4 className="mb-2 text-xs font-semibold text-fg-muted">
				{title} ({edges.length})
			</h4>
			<ul className="space-y-1">
				{visible.map((edge) => {
					const id = edge[direction];
					const other = nodeMap.get(id);
					return (
						<li key={edge.id}>
							<button
								type="button"
								className="w-full rounded-md border border-transparent px-2 py-2 text-left hover:border-border hover:bg-panel-2"
								onClick={() => select(id)}
							>
								<span
									className="block break-all font-mono text-xs text-fg"
									translate="no"
								>
									{other?.data.label ?? id}
								</span>
								<span className="mt-1 block text-xs text-fg-muted">
									{edge.data?.relation ?? "Related"}
								</span>
							</button>
						</li>
					);
				})}
			</ul>
			{edges.length > 10 && (
				<button
					type="button"
					className="mt-1 min-h-9 rounded px-2 text-xs font-medium text-accent hover:underline"
					onClick={() => setExpanded(!expanded)}
				>
					{expanded ? "Show fewer" : `Show all ${edges.length}`}
				</button>
			)}
		</section>
	);
}

function readFilters(): GraphFilters {
	const params = new URLSearchParams(window.location.search);
	const view = params.get("graphView");
	return {
		query: params.get("graphQuery") ?? "",
		type: params.get("graphType") || "all",
		view:
			view === "list" || view === "graph"
				? view
				: window.matchMedia("(max-width: 1023px)").matches
					? "list"
					: "graph",
	};
}

function typeName(type: string): string {
	return type
		.toLowerCase()
		.replaceAll("_", " ")
		.replace(/^./, (letter) => letter.toUpperCase());
}

function typeColor(type: string): string {
	switch (type) {
		case "PROGRAM":
			return "var(--color-accent)";
		case "FUNCTION_BLOCK":
			return "var(--color-success)";
		case "FUNCTION":
			return "var(--color-warning)";
		default:
			return "var(--color-fg-muted)";
	}
}
