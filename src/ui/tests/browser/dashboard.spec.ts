import { expect, test } from "@playwright/test";
import {
	browserPoint,
	click,
	control,
	fill,
	graphNode,
	openDashboard,
	reveal,
	snapshot,
	text,
	waitForLayoutIdle,
} from "./canvas.js";
import { mockDashboard } from "./fixtures.js";

test("shared Rust navigation, persisted theme and server diagnostics", async ({
	page,
}) => {
	const fixture = await mockDashboard(page);
	await openDashboard(page, "/#settings");
	await text(page, "Connection");
	await expect
		.poll(async () => (await snapshot(page)).model.telemetry.events.length)
		.toBe(16);
	await reveal(page, "Reconnect telemetry");
	const connections = fixture.state.connections;
	await click(page, "Reconnect telemetry");
	await expect.poll(() => fixture.state.connections).toBe(connections + 1);
	await expect
		.poll(async () => (await snapshot(page)).model.telemetry.connection.status)
		.toBe("open");
	await expect
		.poll(async () => (await snapshot(page)).model.telemetry.events.length)
		.toBe(16);
	await reveal(page, "Check server");
	const probes = fixture.state.probes;
	await click(page, "Check server");
	await expect.poll(() => fixture.state.probes).toBe(probes + 1);
	await expect
		.poll(async () => (await snapshot(page)).model.probe.data?.ok)
		.toBe(true);
	await click(page, "Switch to light theme");
	await expect(page.locator("html")).toHaveAttribute("data-theme", "light");
	await page.reload();
	await page.waitForFunction(() => window.stgraph !== undefined);
	await expect.poll(async () => (await snapshot(page)).theme).toBe("light");
	await click(page, "Code graph");
	await expect.poll(async () => (await snapshot(page)).page).toBe("graph");
	await page.goBack();
	await expect.poll(async () => (await snapshot(page)).page).toBe("settings");
});

test("graph search, type filtering and inspector preserve selection on refresh", async ({
	page,
}) => {
	await mockDashboard(page);
	await openDashboard(page, "/#graph");
	await expect.poll(async () => (await snapshot(page)).visibleNodes).toBe(12);
	await fill(page, "Find an entity", "Conveyor");
	await expect.poll(async () => (await snapshot(page)).visibleNodes).toBe(1);
	await click(page, "List");
	await click(page, /FB_Conveyor/);
	await expect
		.poll(async () => (await snapshot(page)).graph.selected_id)
		.toBe("FB_Conveyor");
	await click(page, "Refresh graph");
	await expect
		.poll(async () => (await snapshot(page)).graph.selected_id)
		.toBe("FB_Conveyor");
	await page.reload();
	await page.waitForFunction(() => window.stgraph !== undefined);
	await expect
		.poll(async () => (await snapshot(page)).graph.query)
		.toBe("Conveyor");
	await click(page, "Entity type");
	await click(page, /^Program \(/);
	await text(page, "No matching entities");
	await click(page, "Clear filters");
	await expect.poll(async () => (await snapshot(page)).visibleNodes).toBe(12);
});

test("graph canvas supports actual node drag, zoom and fit", async ({
	page,
}) => {
	await mockDashboard(page);
	await openDashboard(page, "/?graphView=graph#graph");
	await expect.poll(async () => (await snapshot(page)).visibleNodes).toBe(12);
	await waitForLayoutIdle(page);
	await click(page, "Pause layout");
	await click(page, "Fit graph");
	const before = await graphNode(page, "FB_Conveyor");
	const neighbor = await graphNode(page, "PRG_Main");
	const canvas = await control(page, "Graph canvas");
	const [x, y, width, height] = before.rect;
	const center = { x: x + width / 2, y: y + height / 2 };
	const target = {
		x: center.x + (center.x < canvas.rect[0] + canvas.rect[2] / 2 ? 60 : -60),
		y: center.y + (center.y < canvas.rect[1] + canvas.rect[3] / 2 ? 35 : -35),
	};
	const start = await browserPoint(page, center.x, center.y);
	const end = await browserPoint(page, target.x, target.y);
	await page.mouse.move(start.x, start.y);
	await page.mouse.down();
	await page.mouse.move(end.x, end.y, { steps: 8 });
	await expect
		.poll(async () => {
			const held = (await graphNode(page, "FB_Conveyor")).rect;
			return Math.hypot(
				held[0] + held[2] / 2 - target.x,
				held[1] + held[3] / 2 - target.y,
			);
		})
		.toBeLessThan(3);
	const stationary = await graphNode(page, "PRG_Main");
	expect(Math.abs(stationary.rect[0] - neighbor.rect[0])).toBeLessThan(1);
	expect(Math.abs(stationary.rect[1] - neighbor.rect[1])).toBeLessThan(1);
	await page.mouse.up();
	await expect
		.poll(async () => (await snapshot(page)).graph.selected_id)
		.toBe("FB_Conveyor");
	await click(page, "Resume layout");
	await waitForLayoutIdle(page);
	await click(page, "Pause layout");
	await click(page, "Fit graph");
	const fittedZoom = (await snapshot(page)).graphZoom;
	const zoomAnchor = (await graphNode(page, "FB_Conveyor")).rect;
	const anchorCenter = {
		x: zoomAnchor[0] + zoomAnchor[2] / 2,
		y: zoomAnchor[1] + zoomAnchor[3] / 2,
	};
	const wheelPoint = await browserPoint(page, anchorCenter.x, anchorCenter.y);
	await page.mouse.move(wheelPoint.x, wheelPoint.y);
	await page.mouse.wheel(0, -180);
	await expect
		.poll(async () => (await snapshot(page)).graphZoom)
		.toBeGreaterThan(fittedZoom);
	await page.waitForTimeout(300);
	const anchored = (await graphNode(page, "FB_Conveyor")).rect;
	expect(
		Math.hypot(
			anchored[0] + anchored[2] / 2 - anchorCenter.x,
			anchored[1] + anchored[3] / 2 - anchorCenter.y,
		),
	).toBeLessThan(2);
	const wheelZoom = (await snapshot(page)).graphZoom;
	await click(page, "Zoom in");
	await expect
		.poll(async () => (await snapshot(page)).graphZoom)
		.toBeGreaterThan(wheelZoom);
	await click(page, "Fit graph");
	await expect
		.poll(async () => (await snapshot(page)).graphZoom)
		.toBeCloseTo(fittedZoom, 4);
	await click(page, "FB_Conveyor");
	await expect
		.poll(async () => (await snapshot(page)).graph.selected_id)
		.toBe("FB_Conveyor");
	await text(page, /Incoming|Outgoing/);
});

test("no workspace, empty graph and failed refresh are distinct", async ({
	page,
}) => {
	const fixture = await mockDashboard(page, { graphStatus: 400 });
	await openDashboard(page, "/#graph");
	await text(page, "Connect a workspace to begin");
	fixture.state.graphStatus = 200;
	fixture.state.graph = { nodes: [], edges: [] };
	await click(page, "Refresh graph");
	await text(page, "No indexed entities yet");
	fixture.state.graphStatus = 503;
	await click(page, "Refresh graph");
	await text(page, /graph is unavailable/i);
});

test("failed refresh retains a visibly stale usable graph", async ({
	page,
}) => {
	const fixture = await mockDashboard(page);
	await openDashboard(page, "/#graph");
	await expect.poll(async () => (await snapshot(page)).visibleNodes).toBe(12);
	fixture.state.graphStatus = 503;
	await click(page, "Refresh graph");
	await expect
		.poll(async () => (await snapshot(page)).model.graph.stale)
		.toBe(true);
	await expect.poll(async () => (await snapshot(page)).visibleNodes).toBe(12);
	await text(page, /temporarily unavailable|stale|retained/i);
});

test("empty connectivity is not reported as a perfect score", async ({
	page,
}) => {
	await mockDashboard(page, { empty: true, events: [] });
	await openDashboard(page, "/#analytics");
	await text(page, "No POUs indexed");
	expect((await snapshot(page)).texts.join("\n")).not.toContain("100%");
});

test("idle dashboard sleeps between network deadlines", async ({ page }) => {
	await mockDashboard(page);
	await openDashboard(page, "/#settings");
	await expect
		.poll(async () => (await snapshot(page)).model.probe.data?.ok)
		.toBe(true);
	await page.mouse.move(1435, 950);
	await page.waitForTimeout(500);
	const before = (await snapshot(page)).frames;
	await page.waitForTimeout(1400);
	expect((await snapshot(page)).frames - before).toBeLessThan(12);
});

for (const { width, theme } of [
	{ width: 320, theme: "dark" },
	{ width: 768, theme: "dark" },
	{ width: 1440, theme: "dark" },
	{ width: 1440, theme: "light" },
]) {
	test(`all Rust screens render at ${width}px in ${theme} theme`, async ({
		page,
	}, testInfo) => {
		await page.setViewportSize({ width, height: 960 });
		await page.addInitScript(
			(value) => localStorage.setItem("st-graph-theme", value),
			theme,
		);
		await mockDashboard(page);
		await openDashboard(page);
		for (const [label, hash, heading] of [
			["Activity", "radar", "Workspace activity"],
			["Code graph", "graph", "Code graph"],
			["Workspace", "analytics", "Workspace overview"],
			["Connection", "settings", "Connection"],
		]) {
			await click(page, label);
			await expect.poll(async () => (await snapshot(page)).page).toBe(hash);
			await text(page, heading);
			expect(
				await page.evaluate(() => document.documentElement.scrollWidth),
			).toBeLessThanOrEqual(width);
			expect(
				await page.evaluate(() => document.documentElement.scrollHeight),
			).toBeLessThanOrEqual(960);
			if (hash === "graph" && width < 880)
				expect((await snapshot(page)).graph.display).toBe("List");
			if (hash === "graph" && width >= 880) await waitForLayoutIdle(page);
			if (hash === "analytics") {
				for (const statistic of [
					"Indexed entities",
					"Relationships",
					"Indexed files",
				]) {
					const card = await control(page, statistic);
					expect(card.rect[2]).toBeGreaterThanOrEqual(180);
					expect(card.rect[0] + card.rect[2]).toBeLessThanOrEqual(width - 12);
				}
			}
			const shot = testInfo.outputPath(`${hash}-${width}-${theme}.png`);
			await page.screenshot({ path: shot });
			await testInfo.attach(`${label} ${width}px ${theme}`, {
				path: shot,
				contentType: "image/png",
			});
		}
	});
}
