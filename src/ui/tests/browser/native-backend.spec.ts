import { expect, test } from "@playwright/test";

test("native Rust serves the graph, runtime identity, indexing and recoverable export", async ({ page, request }) => {
    test.skip(!process.env.STGRAPH_TEST_BINARY, "Native artifact fixture is selected by CI");
    await page.goto("/#settings");
    await expect(page.getByText(/rustc 1\./).first()).toBeVisible({ timeout: 30_000 });
    await page.getByRole("navigation").getByRole("link", { name: /^Code graph\b/ }).click();
    await expect(page.getByText(/2 of 2 entities/)).toBeVisible({ timeout: 30_000 });
    await page.getByRole("button", { name: "List", exact: true }).click();
    await expect(page.getByRole("list", { name: "Indexed entities" })).toContainText("BrowserMain");
    await expect(page.getByRole("list", { name: "Indexed entities" })).toContainText("FB_Motor");
    const graph = await (await request.get("/api/graph/snapshot")).json();
    expect(graph.nodes).toHaveLength(2);
    expect(graph.edges.some((edge: {label: string}) => edge.label === "CALLS")).toBe(true);
    const indexed = await request.post("/api/actions/index", {data: {mode: "incremental"}});
    expect(indexed.ok()).toBe(true);
    await expect.poll(async () => (await (await request.get("/healthz")).json()).ok).toBe(true);
    const exported = await request.post("/api/actions/obsidian");
    expect(exported.ok()).toBe(true);
    const result = await exported.json();
    expect(result.ok).toBe(true);
    expect(result.pousExported).toBe(2);
    const again = await request.post("/api/actions/obsidian");
    expect(again.ok()).toBe(true);
    expect((await again.json()).filesSkipped).toBeGreaterThanOrEqual(2);
});
