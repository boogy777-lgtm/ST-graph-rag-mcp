import AxeBuilder from "@axe-core/playwright";
import { expect, test } from "@playwright/test";
import { mockDashboard } from "./fixtures.js";

test("navigation, theme, and server diagnostics reflect real state", async ({
	page,
}) => {
	await mockDashboard(page);
	await page.goto("/#settings");
	await expect(
		page.getByRole("heading", { name: "Connection", exact: true }),
	).toBeVisible();
	await expect(
		page.getByRole("navigation").getByRole("link", { name: /^Connection\b/ }),
	).toHaveAttribute("aria-current", "page");
	await expect(page.getByText("16 buffered", { exact: true })).toBeVisible();
	await page.getByRole("button", { name: "Reconnect telemetry" }).click();
	await expect(page.getByText("16 buffered", { exact: true })).toBeVisible();
	await page.getByRole("button", { name: "Check server", exact: true }).click();
	await expect(page.getByText(/The HTTP server is responding/)).toBeVisible();
	await page.getByRole("button", { name: "Switch to light theme" }).click();
	await expect(page.locator("html")).toHaveAttribute("data-theme", "light");
	await page.reload();
	await expect(page.locator("html")).toHaveAttribute("data-theme", "light");
	await page
		.getByRole("navigation")
		.getByRole("link", { name: /^Code graph\b/ })
		.click();
	await expect(
		page.getByRole("heading", { name: "Code graph", exact: true }),
	).toBeVisible();
	await page.goBack();
	await expect(
		page.getByRole("heading", { name: "Connection", exact: true }),
	).toBeVisible();
});

test("graph search, type filtering, and list inspection survive refresh", async ({
	page,
}) => {
	await mockDashboard(page);
	await page.goto("/#graph");
	await expect(page.getByText(/12 of 12 entities/)).toBeVisible();
	await page.getByLabel("Find an entity", { exact: true }).fill("Conveyor");
	await expect(page.getByText(/1 of 12 entities/)).toBeVisible();
	await page.getByRole("button", { name: "List", exact: true }).click();
	await page
		.getByRole("list", { name: "Indexed entities" })
		.getByRole("button", { name: /FB_Conveyor/ })
		.click();
	await expect(page.locator("#graph-entity-details")).toContainText(
		"FB_Conveyor",
	);
	await page.getByRole("button", { name: "Refresh graph" }).click();
	await expect(page.locator("#graph-entity-details")).toContainText(
		"FB_Conveyor",
	);
	await page.reload();
	await expect(page.getByLabel("Find an entity", { exact: true })).toHaveValue(
		"Conveyor",
	);
	await page.getByLabel("Entity type", { exact: true }).selectOption("PROGRAM");
	await expect(
		page.getByRole("heading", { name: "No matching entities" }),
	).toBeVisible();
	await page
		.getByRole("button", { name: "Clear filters", exact: true })
		.last()
		.click();
	await expect(page.getByText(/12 of 12 entities/)).toBeVisible();
});

test("graph distinguishes no workspace, an empty index, and a failed snapshot", async ({
	page,
}) => {
	const fixture = await mockDashboard(page, { graphStatus: 400 });
	await page.goto("/#graph");
	await expect(
		page.getByRole("heading", { name: "Connect a workspace to begin" }),
	).toBeVisible();
	fixture.state.graphStatus = 200;
	fixture.state.graph = { nodes: [], edges: [] };
	await page.getByRole("button", { name: "Refresh graph" }).click();
	await expect(
		page.getByRole("heading", { name: "No indexed entities yet" }),
	).toBeVisible();
	fixture.state.graphStatus = 503;
	await page.getByRole("button", { name: "Refresh graph" }).click();
	await expect(
		page.getByRole("heading", { name: "The graph is unavailable" }),
	).toBeVisible();
});

test("empty database is not represented as a perfect health score", async ({
	page,
}) => {
	await mockDashboard(page, { empty: true, events: [] });
	await page.goto("/#analytics");
	await expect(
		page.getByRole("heading", { name: "Graph connectivity" }),
	).toBeVisible();
	await expect(
		page.getByText("No POUs indexed", { exact: true }),
	).toBeVisible();
	await expect(page.getByText("100%", { exact: true })).toHaveCount(0);
});

for (const { width, theme } of [
	{ width: 320, theme: "dark" },
	{ width: 768, theme: "dark" },
	{ width: 1440, theme: "dark" },
	{ width: 1440, theme: "light" },
]) {
	test(`all screens reflow at ${width}px in ${theme} theme and expose accessible controls`, async ({
		page,
	}, testInfo) => {
		await page.setViewportSize({ width, height: 960 });
		await page.addInitScript((value) => {
			localStorage.setItem("st-graph-theme", value);
		}, theme);
		await mockDashboard(page);
		await page.goto("/#radar");
		for (const [section, title] of [
			["Activity", "Workspace activity"],
			["Code graph", "Code graph"],
			["Workspace", "Workspace overview"],
			["Connection", "Connection"],
		]) {
			await page
				.getByRole("navigation")
				.getByRole("link", { name: new RegExp(`^${section}\\b`) })
				.click();
			await expect(
				page.getByRole("heading", { name: title, exact: true }),
			).toBeVisible();
			if (section === "Code graph") {
				await expect(page.getByText(/12 of 12 entities/)).toBeVisible();
			}
			if (section === "Workspace") {
				await expect(
					page.getByRole("list", {
						name: "Entities ranked by incoming relationship count",
					}),
				).toBeVisible();
			}
			await expect
				.poll(() =>
					page.evaluate(
						() => document.documentElement.scrollWidth <= window.innerWidth,
					),
				)
				.toBe(true);
			expect
				.soft(
					await page.evaluate(() => document.documentElement.scrollHeight),
					`${section} scrolls inside the dashboard without extending the document`,
				)
				.toBeLessThanOrEqual(960);
			const results = await new AxeBuilder({ page })
				.withTags(["wcag2a", "wcag2aa", "wcag21a", "wcag21aa"])
				.analyze();
			expect
				.soft(results.violations, `${section}, ${width}px, ${theme}`)
				.toEqual([]);
			const shot = testInfo.outputPath(
				`${section.toLowerCase().replaceAll(" ", "-")}-${width}-${theme}.png`,
			);
			await page.screenshot({
				path: shot,
				fullPage: true,
				animations: "disabled",
			});
			await testInfo.attach(`${section} ${width}px ${theme}`, {
				path: shot,
				contentType: "image/png",
			});
			if (section === "Workspace") {
				const details = page.getByRole("heading", {
					name: "Most referenced entities",
				});
				await details.scrollIntoViewIfNeeded();
				await expect(details).toBeInViewport();
				const detailsShot = testInfo.outputPath(
					`workspace-details-${width}-${theme}.png`,
				);
				await page.screenshot({
					path: detailsShot,
					fullPage: true,
					animations: "disabled",
				});
				await testInfo.attach(`Workspace details ${width}px ${theme}`, {
					path: detailsShot,
					contentType: "image/png",
				});
			}
		}
	});
}
