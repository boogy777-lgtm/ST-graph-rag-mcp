import { expect, test } from "@playwright/test";
import { mockDashboard } from "./fixtures.js";

test("destructive rebuild requires keyboard confirmation and supports cancel", async ({
	page,
}) => {
	const fixture = await mockDashboard(page);
	await page.goto("/#analytics");
	const trigger = page.getByRole("button", {
		name: "Clear & rebuild",
		exact: true,
	});
	await trigger.click();
	const dialog = page.getByRole("alertdialog");
	await expect(dialog).toBeVisible();
	await expect(
		dialog.getByRole("button", { name: "Keep current graph" }),
	).toBeFocused();
	await page.keyboard.press("Escape");
	await expect(dialog).toHaveCount(0);
	await expect(trigger).toBeFocused();
	expect(fixture.state.indexRequests).toEqual([]);
	await trigger.click();
	await dialog
		.getByRole("button", { name: "Clear & rebuild graph", exact: true })
		.click();
	await expect.poll(() => fixture.state.indexRequests).toEqual(["wipe"]);
	await expect(
		page.getByRole("button", { name: "Sync changed files" }),
	).toBeDisabled();
});

test("failed index requests surface an actionable message and can be retried", async ({
	page,
}) => {
	const fixture = await mockDashboard(page);
	let reject = true;
	await page.route("**/api/actions/index", async (route) => {
		if (reject)
			return route.fulfill({
				status: 409,
				json: { error: "A workspace indexing run is already active" },
			});
		return route.fallback();
	});
	await page.goto("/#analytics");
	await page.getByRole("button", { name: "Sync changed files" }).click();
	await expect(
		page.getByText(/Indexing request failed.*already active/),
	).toBeVisible();
	await expect(
		page.getByRole("button", { name: "Sync changed files" }),
	).toBeEnabled();
	reject = false;
	await page.getByRole("button", { name: "Try again", exact: true }).click();
	await expect.poll(() => fixture.state.indexRequests).toEqual(["incremental"]);
	await expect(page.getByText(/Index request accepted/)).toBeVisible();
});

test("an acknowledged run stays locked through file errors and unlocks only at completion", async ({
	page,
}) => {
	const fixture = await mockDashboard(page);
	await page.goto("/#analytics");
	await page.getByRole("button", { name: "Sync changed files" }).click();
	await expect.poll(() => fixture.state.indexRequests.length).toBe(1);
	await expect(
		page.getByRole("button", { name: "Re-index all files" }),
	).toBeDisabled();
	const ts = Date.now();
	fixture.emit([
		{
			id: 100,
			ts,
			kind: "index_started",
			workspace: "D:\\PLC\\PackagingLine",
			totalFiles: 2,
		},
		{
			id: 101,
			ts: ts + 10,
			kind: "index_file_failed",
			file: "FB_Drive.st",
			index: 1,
			total: 2,
			error: "Syntax error",
		},
	]);
	await expect(
		page.getByRole("button", { name: "Sync changed files" }),
	).toBeDisabled();
	await expect(page.getByText("Indexing", { exact: true })).toBeVisible();
	fixture.emit([
		{
			id: 102,
			ts: ts + 30,
			kind: "index_done",
			workspace: "D:\\PLC\\PackagingLine",
			indexedFiles: 1,
			skippedFiles: 0,
			totalEntities: 2,
			totalEdges: 1,
			totalTimeMs: 30,
		},
	]);
	await expect(
		page.getByRole("button", { name: "Sync changed files" }),
	).toBeEnabled();
	await expect(
		page.getByText("Finished with file errors", { exact: true }),
	).toBeVisible();
	expect(fixture.state.indexRequests).toHaveLength(1);
});

test("export uses backend file counts and gives inline completion", async ({
	page,
}) => {
	const fixture = await mockDashboard(page);
	await page.goto("/#analytics");
	await page
		.getByRole("button", { name: "Export to Obsidian", exact: true })
		.click();
	await expect(
		page.getByText(/Export complete: 12 files written, 3 unchanged/),
	).toBeVisible();
	expect(fixture.state.exports).toBe(1);
});
