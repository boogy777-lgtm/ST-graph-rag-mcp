import { expect, test } from "@playwright/test";
import {
	click,
	control,
	disabled,
	openDashboard,
	snapshot,
	text,
} from "./canvas.js";
import { mockDashboard } from "./fixtures.js";

test("rebuild requires explicit confirmation, cancel focus and Escape work", async ({
	page,
}) => {
	const fixture = await mockDashboard(page);
	await openDashboard(page, "/#analytics");
	await click(page, "Clear & rebuild");
	await expect
		.poll(async () => (await snapshot(page)).confirmationOpen)
		.toBe(true);
	await expect
		.poll(async () => (await control(page, "Keep current graph")).focused)
		.toBe(true);
	await page.keyboard.press("Escape");
	await expect
		.poll(async () => (await snapshot(page)).confirmationOpen)
		.toBe(false);
	expect(fixture.state.indexRequests).toEqual([]);
	await click(page, "Clear & rebuild");
	await click(page, "Clear & rebuild graph");
	await expect.poll(() => fixture.state.indexRequests).toEqual(["wipe"]);
	await disabled(page, "Sync changed files");
});

test("index request failure is visible and retry submits the original mode", async ({
	page,
}) => {
	const fixture = await mockDashboard(page);
	let reject = true;
	await page.route("**/api/actions/index", async (route) =>
		reject
			? route.fulfill({
					status: 409,
					json: { error: "A workspace indexing run is already active" },
				})
			: route.fallback(),
	);
	await openDashboard(page, "/#analytics");
	await click(page, "Sync changed files");
	await text(page, /already active/);
	await disabled(page, "Sync changed files", false);
	reject = false;
	await click(page, "Try again");
	await expect.poll(() => fixture.state.indexRequests).toEqual(["incremental"]);
	await text(page, "Index request accepted");
});

test("accepted indexing stays locked through file errors until terminal telemetry", async ({
	page,
}) => {
	const fixture = await mockDashboard(page);
	await openDashboard(page, "/#analytics");
	await click(page, "Sync changed files");
	await expect.poll(() => fixture.state.indexRequests.length).toBe(1);
	await disabled(page, "Re-index all files");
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
	await disabled(page, "Sync changed files");
	await text(page, "Indexing");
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
	await disabled(page, "Sync changed files", false);
	await text(page, "Finished with file errors");
	expect(fixture.state.indexRequests).toHaveLength(1);
});

test("Obsidian export reports actual backend file counts", async ({ page }) => {
	const fixture = await mockDashboard(page);
	await openDashboard(page, "/#analytics");
	await click(page, "Export to Obsidian");
	await text(page, /12 files written.*3 unchanged/);
	expect(fixture.state.exports).toBe(1);
});
