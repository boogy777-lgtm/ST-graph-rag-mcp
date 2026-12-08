import { readFile } from "node:fs/promises";
import { expect, test } from "@playwright/test";
import {
	click,
	control,
	fill,
	openDashboard,
	snapshot,
	text,
} from "./canvas.js";
import { mockDashboard, sampleEvents } from "./fixtures.js";

test("activity search finds tool errors and raw payloads and preserves URL history", async ({
	page,
}) => {
	await mockDashboard(page);
	await openDashboard(page);
	await fill(page, "Search tool calls", "LegacyDrive");
	await text(page, "get_entity_source");
	await click(page, "Raw events");
	await expect
		.poll(async () => (await snapshot(page)).activity.query)
		.toBe("LegacyDrive");
	await text(page, /LegacyDrive/);
	await click(page, "Clear activity search");
	await expect.poll(async () => (await snapshot(page)).activity.query).toBe("");
	await page.goBack();
	await expect
		.poll(async () => (await snapshot(page)).activity.query)
		.toBe("LegacyDrive");
	await page.goForward();
	await expect.poll(async () => (await snapshot(page)).activity.query).toBe("");
});

test("paused events stay stable, resume and download exact newest-first JSON", async ({
	page,
}) => {
	const fixture = await mockDashboard(page);
	await openDashboard(page, "/?activityView=raw#radar");
	await text(page, "16 matching events");
	await click(page, "Pause updates");
	const event = {
		id: 17,
		ts: sampleEvents[15].ts + 1000,
		kind: "index_file_failed",
		file: "FB_NewDrive.st",
		error: "Unexpected token",
	};
	fixture.emit([event]);
	await expect.poll(async () => (await snapshot(page)).pendingEvents).toBe(1);
	await text(page, "16 matching events");
	await click(page, /^Resume live/);
	await text(page, "17 matching events");
	await click(page, "index_file_failed event 17");
	await text(page, /Unexpected token/);
	const downloaded = page.waitForEvent("download");
	await click(page, "Export JSON");
	const file = await (await downloaded).path();
	if (!file) throw new Error("JSON export did not create a download");
	const events = JSON.parse(await readFile(file, "utf8"));
	expect(events).toHaveLength(17);
	expect(events[0]).toEqual(event);
});

test("older telemetry pages freeze the snapshot until resume", async ({
	page,
}) => {
	const events = Array.from({ length: 250 }, (_, index) => ({
		id: index + 1,
		ts: 1760000000000 + index,
		kind: "lsp_progress",
		message: `Progress update ${index + 1}`,
	}));
	const fixture = await mockDashboard(page, { events });
	await openDashboard(page, "/?activityView=raw#radar");
	await text(page, "Progress update 250");
	await click(page, "Older events");
	await expect.poll(async () => (await snapshot(page)).paused).toBe(true);
	await expect.poll(async () => (await snapshot(page)).rawPage).toBe(1);
	await text(page, "Progress update 150");
	fixture.emit([
		{
			id: 251,
			ts: events[249].ts + 1,
			kind: "lsp_progress",
			message: "Progress update 251",
		},
	]);
	await expect.poll(async () => (await snapshot(page)).pendingEvents).toBe(1);
	await text(page, "Progress update 150");
	await click(page, /^Resume live/);
	await text(page, "Progress update 251");
	await expect.poll(async () => (await snapshot(page)).rawPage).toBe(0);
});

test("canvas controls retain real keyboard focus and activate with Enter", async ({
	page,
}) => {
	await mockDashboard(page);
	await openDashboard(page);
	await click(page, "Raw events");
	await expect
		.poll(async () => (await control(page, "Raw events")).focused)
		.toBe(true);
	await page.keyboard.press("Tab");
	await expect
		.poll(async () => (await control(page, "Pause updates")).focused)
		.toBe(true);
	await page.keyboard.press("Enter");
	await expect.poll(async () => (await snapshot(page)).paused).toBe(true);
	await expect
		.poll(async () => (await control(page, /^Resume live/)).focused)
		.toBe(true);
	await page.keyboard.press("Enter");
	await expect.poll(async () => (await snapshot(page)).paused).toBe(false);
	await expect
		.poll(async () => (await control(page, "Pause updates")).focused)
		.toBe(true);
});
