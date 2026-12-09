import { expect, test } from "@playwright/test";
import {
	browserPoint,
	click,
	control,
	graphNode,
	openDashboard,
	snapshot,
	waitForLayoutIdle,
} from "./canvas.js";
import { mockDashboard, sampleGraph } from "./fixtures.js";

for (const topology of ["isolated", "cycle"] as const) {
	test(`desktop force layout spreads ${topology} entities across both axes`, async ({
		page,
	}, testInfo) => {
		await page.setViewportSize({ width: 1440, height: 960 });
		const fixture = await mockDashboard(page);
		fixture.state.graph = {
			nodes: sampleGraph.nodes,
			edges:
				topology === "isolated"
					? []
					: sampleGraph.nodes.map((node, index, nodes) => ({
							id: `cycle-${index}`,
							source: node.id,
							target: nodes[(index + 1) % nodes.length].id,
							label: "CALLS",
						})),
		};
		await openDashboard(page, "/?graphView=graph#graph");
		await expect.poll(async () => (await snapshot(page)).visibleNodes).toBe(12);
		await waitForLayoutIdle(page);
		await click(page, "Fit graph");
		const nodes = await Promise.all(
			sampleGraph.nodes.map((node) => graphNode(page, node.id)),
		);
		const xs = nodes.map((node) => node.rect[0] + node.rect[2] / 2);
		const ys = nodes.map((node) => node.rect[1] + node.rect[3] / 2);
		expect(Math.max(...xs) - Math.min(...xs)).toBeGreaterThan(100);
		expect(Math.max(...ys) - Math.min(...ys)).toBeGreaterThan(100);
		expect(new Set(xs.map((x) => Math.round(x / 8))).size).toBeGreaterThan(4);
		expect(new Set(ys.map((y) => Math.round(y / 8))).size).toBeGreaterThan(4);
		expect((await snapshot(page)).visibleEdges).toBe(
			topology === "isolated" ? 0 : 12,
		);
		await testInfo.attach(`desktop-${topology}-graph`, {
			body: await page.screenshot(),
			contentType: "image/png",
		});
	});
}

test("desktop graph keeps its camera, selection and cooled layout on unchanged refresh", async ({
	page,
}) => {
	await mockDashboard(page);
	await openDashboard(page, "/?graphView=graph#graph");
	await expect.poll(async () => (await snapshot(page)).visibleNodes).toBe(12);
	await waitForLayoutIdle(page);
	await click(page, "Fit graph");
	await click(page, "FB_Conveyor");
	const canvas = await control(page, "Graph canvas");
	const background = await browserPoint(
		page,
		canvas.rect[0] + 12,
		canvas.rect[1] + 12,
	);
	const panTarget = await browserPoint(
		page,
		canvas.rect[0] + 42,
		canvas.rect[1] + 32,
	);
	const beforePan = await graphNode(page, "FB_Conveyor");
	const referenceBeforePan = await graphNode(page, "PRG_Main");
	await page.mouse.move(background.x, background.y);
	await page.mouse.down();
	await page.mouse.move(panTarget.x, panTarget.y, { steps: 6 });
	await page.mouse.up();
	await expect
		.poll(
			async () =>
				(await graphNode(page, "FB_Conveyor")).rect[0] - beforePan.rect[0],
		)
		.toBeGreaterThan(15);
	const afterPan = await graphNode(page, "FB_Conveyor");
	const panDelta = [
		afterPan.rect[0] - beforePan.rect[0],
		afterPan.rect[1] - beforePan.rect[1],
	];
	expect(panDelta[0]).toBeLessThanOrEqual(31);
	expect(panDelta[1]).toBeGreaterThan(8);
	expect(panDelta[1]).toBeLessThanOrEqual(21);
	const referenceAfterPan = await graphNode(page, "PRG_Main");
	for (const axis of [0, 1]) {
		expect(
			referenceAfterPan.rect[axis] - referenceBeforePan.rect[axis],
		).toBeCloseTo(panDelta[axis], 3);
	}
	const before = await snapshot(page);
	const nodes = await Promise.all(
		sampleGraph.nodes.map((node) => graphNode(page, node.id)),
	);
	const refreshed = page.waitForResponse((response) =>
		response.url().endsWith("/api/graph/snapshot"),
	);
	await click(page, "Refresh graph");
	await refreshed;
	await expect
		.poll(async () => (await snapshot(page)).model.graph.updated_at)
		.not.toBe(before.model.graph.updated_at);
	const after = await snapshot(page);
	expect(after.model.graph.revision).toBe(before.model.graph.revision);
	expect(after.layoutActive).toBe(false);
	expect(after.graphZoom).toBe(before.graphZoom);
	expect(after.graph.selected_id).toBe("FB_Conveyor");
	for (const node of nodes) {
		expect((await graphNode(page, node.label)).rect).toEqual(node.rect);
	}
});

test("cooled graph sleeps and reset resumes bounded layout animation", async ({
	page,
}) => {
	await mockDashboard(page);
	await openDashboard(page, "/?graphView=graph#graph");
	await expect.poll(async () => (await snapshot(page)).visibleNodes).toBe(12);
	await waitForLayoutIdle(page);
	await page.mouse.move(1435, 950);
	await page.waitForTimeout(500);
	const frames = (await snapshot(page)).frames;
	await page.waitForTimeout(1400);
	expect((await snapshot(page)).frames - frames).toBeLessThan(12);
	await click(page, "Reset layout");
	await expect.poll(async () => (await snapshot(page)).layoutActive).toBe(true);
	await waitForLayoutIdle(page);
	await expect.poll(async () => (await snapshot(page)).visibleNodes).toBe(12);
	await click(page, "Fit graph");
	await click(page, "FB_Conveyor");
	expect((await snapshot(page)).graph.selected_id).toBe("FB_Conveyor");
});

test("desktop clustered graph renders in dark and light themes", async ({
	page,
}, testInfo) => {
	await page.setViewportSize({ width: 1440, height: 960 });
	const fixture = await mockDashboard(page);
	const nodes = Array.from({ length: 60 }, (_, index) => {
		const group = Math.floor(index / 14) + 1;
		const member = index % 14;
		const type =
			index >= 56 || member === 13
				? "FUNCTION"
				: member === 0
					? "PROGRAM"
					: "FUNCTION_BLOCK";
		const label =
			index >= 56
				? `FC_Utility_${index - 55}`
				: member === 0
					? `PRG_Line_${group}`
					: member === 13
						? `FC_Scale_${group}`
						: `FB_L${group}_${member % 2 ? "Motor" : "Valve"}_${member}`;
		return {
			id: label,
			type: type === "FUNCTION_BLOCK" ? "functionBlock" : "program",
			position: { x: 0, y: 0 },
			data: { label, type },
		};
	});
	const edges: typeof sampleGraph.edges = [];
	const connect = (source: number, target: number) => {
		edges.push({
			id: `cluster-${source}-${target}`,
			source: nodes[source].id,
			target: nodes[target].id,
			label: "CALLS",
		});
	};
	for (let group = 0; group < 4; group++) {
		const root = group * 14;
		for (let member = 1; member < 14; member++) connect(root, root + member);
		for (let member = 1; member < 12; member += 2)
			connect(root + member, root + member + 1);
		if (group > 0) connect(root - 14, root);
	}
	fixture.state.graph = { nodes, edges };
	await openDashboard(page, "/?graphView=graph#graph");
	await expect.poll(async () => (await snapshot(page)).visibleNodes).toBe(60);
	await waitForLayoutIdle(page);
	await click(page, "Fit graph");
	for (const theme of ["dark", "light"] as const) {
		if (theme === "light") await click(page, "Switch to light theme");
		await expect.poll(async () => (await snapshot(page)).theme).toBe(theme);
		for (const index of [0, 14, 28, 42]) await graphNode(page, nodes[index].id);
		await page.mouse.move(1435, 950);
		await page.waitForTimeout(300);
		const path = testInfo.outputPath(`graph-clusters-1440-${theme}.png`);
		await page.screenshot({ path });
		await testInfo.attach(`Clustered graph ${theme}`, {
			path,
			contentType: "image/png",
		});
		if (theme === "dark") {
			await click(page, "PRG_Line_1");
			await expect
				.poll(async () => (await snapshot(page)).graph.selected_id)
				.toBe("PRG_Line_1");
			await page.mouse.move(1435, 950);
			await page.waitForTimeout(300);
			const selectedPath = testInfo.outputPath(
				"graph-clusters-1440-selected-dark.png",
			);
			await page.screenshot({ path: selectedPath });
			await testInfo.attach("Selected program and relationships", {
				path: selectedPath,
				contentType: "image/png",
			});
			await click(page, "Clear selected entity");
		}
	}
});
