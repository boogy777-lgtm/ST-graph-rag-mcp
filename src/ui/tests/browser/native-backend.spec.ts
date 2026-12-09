import { expect, test } from "@playwright/test";
import { click, openDashboard, snapshot, text } from "./canvas.js";

test("packaged Rust WASM dashboard uses real Trust graph, native actions and recoverable export", async ({
	page,
	request,
}) => {
	test.skip(
		!process.env.STGRAPH_TEST_BINARY,
		"Native artifact fixture is selected by CI",
	);
	await openDashboard(page, "/#settings");
	await text(page, /rustc 1\./);
	expect((await snapshot(page)).model.telemetry.runtime?.kind).toBe("rust");
	const wasm = await request.get("/assets/stgraph_ui_bg.wasm");
	expect(wasm.headers()["content-type"]).toBe("application/wasm");
	expect((await wasm.body()).subarray(0, 4).toString("hex")).toBe("0061736d");
	await click(page, "Code graph");
	await expect
		.poll(async () => (await snapshot(page)).visibleNodes, { timeout: 30_000 })
		.toBe(2);
	await click(page, "List");
	await text(page, "BrowserMain");
	await text(page, "FB_Motor");
	const graph = await (await request.get("/api/graph/snapshot")).json();
	expect(graph.nodes).toHaveLength(2);
	expect(
		graph.edges.some((edge: { label: string }) => edge.label === "CALLS"),
	).toBe(true);
	await click(page, "Workspace");
	await click(page, "Sync changed files");
	await expect
		.poll(async () => (await snapshot(page)).model.action.pending)
		.toBeNull();
	await expect
		.poll(async () => (await snapshot(page)).model.action.awaiting_progress)
		.toBe(false);
	await click(page, "Export to Obsidian");
	await text(page, /Export complete/);
	const again = await request.post("/api/actions/obsidian");
	expect(again.ok()).toBe(true);
	expect((await again.json()).filesSkipped).toBeGreaterThanOrEqual(2);
});
