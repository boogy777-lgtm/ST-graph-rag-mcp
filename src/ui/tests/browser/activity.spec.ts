import { readFile } from "node:fs/promises";
import { expect, test } from "@playwright/test";
import { mockDashboard, sampleEvents } from "./fixtures.js";

test("tool search is contextual and failed calls expose readable details", async ({
	page,
}) => {
	await mockDashboard(page);
	await page.goto("/#radar");
	const calls = page.getByRole("region", { name: "MCP tool calls" });
	await expect(calls.locator("details")).toHaveCount(6);
	await expect(
		page.locator("summary").filter({ hasText: "Event types" }),
	).toHaveCount(0);
	await page.getByLabel("Search tool calls", { exact: true }).fill("failed");
	await expect(calls.locator("details")).toHaveCount(1);
	await calls
		.locator("summary")
		.filter({ hasText: "get_entity_source" })
		.click();
	await expect(calls.locator("details[open]")).toContainText("call-source");
	await expect(calls.locator("details[open] dd").last()).toHaveText(
		"Entity FB_LegacyDrive was not found in the current index. Sync the workspace and check the entity name.",
	);
	await page
		.getByLabel("Search tool calls", { exact: true })
		.fill("no-such-tool-8924");
	await expect(
		page.getByRole("heading", { name: "No matching tool calls" }),
	).toBeVisible();
	await page.getByRole("button", { name: "Clear search", exact: true }).click();
	await expect(calls.locator("details")).toHaveCount(6);
});

test("raw filters persist in the URL through reload and browser history", async ({
	page,
}) => {
	await mockDashboard(page);
	await page.goto("/?keep=preserved#radar");
	await page.getByRole("tab", { name: "Raw events", exact: true }).click();
	await page.locator("summary").filter({ hasText: "Event types" }).click();
	await page.getByRole("button", { name: /^tool failed/ }).click();
	const events = page.getByRole("region", { name: "Telemetry events" });
	await expect(events.locator("details")).toHaveCount(1);
	await page
		.getByLabel("Search raw events", { exact: true })
		.fill("LegacyDrive");
	await expect(events.locator("details")).toHaveCount(1);
	await expect
		.poll(() => new URL(page.url()).searchParams.get("keep"))
		.toBe("preserved");
	await expect
		.poll(() => new URL(page.url()).searchParams.get("eventKinds"))
		.toBe("tool_failed");
	await page.reload();
	await expect(
		page.getByRole("tab", { name: "Raw events", exact: true }),
	).toHaveAttribute("aria-selected", "true");
	await expect(
		page.getByLabel("Search raw events", { exact: true }),
	).toHaveValue("LegacyDrive");
	await expect(events.locator("details")).toHaveCount(1);
	await page.locator("summary").filter({ hasText: "Event types" }).click();
	await expect(
		page.getByRole("button", { name: /^tool failed/ }),
	).toHaveAttribute("aria-pressed", "true");
	await page
		.getByRole("button", { name: "Clear activity search", exact: true })
		.click();
	await expect(
		page.getByLabel("Search raw events", { exact: true }),
	).toHaveValue("");
	await page.goBack();
	await expect(
		page.getByLabel("Search raw events", { exact: true }),
	).toHaveValue("LegacyDrive");
	await page.goForward();
	await expect(
		page.getByLabel("Search raw events", { exact: true }),
	).toHaveValue("");
	await expect.poll(() => new URL(page.url()).hash).toBe("#radar");
});

test("paused raw view stays stable and resumes with newest data and a usable export", async ({
	page,
}) => {
	const fixture = await mockDashboard(page);
	await page.goto("/?activityView=raw#radar");
	const events = page.getByRole("region", { name: "Telemetry events" });
	await expect(events.locator("details")).toHaveCount(16);
	await page
		.getByRole("button", { name: "Pause updates", exact: true })
		.click();
	const event = {
		id: 17,
		ts: sampleEvents[sampleEvents.length - 1].ts + 1000,
		kind: "index_file_failed" as const,
		file: "D:\\PLC\\PackagingLine\\FB_NewDrive.st",
		error: "Unexpected token in motor control block",
	};
	fixture.emit([event]);
	await expect(
		page.getByRole("button", { name: /Resume live.*1 new/ }),
	).toBeVisible();
	await expect(events.locator("details")).toHaveCount(16);
	await page.getByRole("button", { name: /Resume live/ }).click();
	await expect(events.locator("details")).toHaveCount(17);
	await expect(events.locator("summary").first()).toContainText(
		"index_file_failed",
	);
	await expect
		.poll(() => events.evaluate((element) => element.scrollTop))
		.toBe(0);
	await events.locator("summary").first().click();
	await expect(
		page.getByLabel("Full payload for index_file_failed event 17"),
	).toHaveValue(JSON.stringify(event, null, 2));
	const downloadPromise = page.waitForEvent("download");
	await page.getByRole("button", { name: "Export JSON", exact: true }).click();
	const download = await downloadPromise;
	const file = await download.path();
	if (!file)
		throw new Error("Activity export did not create a downloadable file");
	const exported = JSON.parse(await readFile(file, "utf8"));
	await expect(exported).toHaveLength(17);
	await expect(exported[0]).toEqual(event);
});

test("large event buffers remain paginated and inspecting older pages freezes the view", async ({
	page,
}) => {
	const initial = Array.from({ length: 250 }, (_, index) => ({
		id: index + 1,
		ts: 1760000000000 + index,
		kind: "lsp_progress" as const,
		message: `Progress update ${index + 1}`,
	}));
	const fixture = await mockDashboard(page, { events: initial });
	await page.goto("/?activityView=raw#radar");
	const events = page.getByRole("region", { name: "Telemetry events" });
	await expect(events.locator("details")).toHaveCount(100);
	await expect(events.locator("summary").first()).toContainText(
		"Progress update 250",
	);
	await page.getByRole("button", { name: "Older events", exact: true }).click();
	await expect(
		page.getByRole("button", { name: "Resume live", exact: true }),
	).toBeVisible();
	await expect(events.locator("details")).toHaveCount(100);
	await expect(events.locator("summary").first()).toContainText(
		"Progress update 150",
	);
	fixture.emit([
		{
			id: 251,
			ts: initial[249].ts + 1,
			kind: "lsp_progress",
			message: "Progress update 251",
		},
	]);
	await expect(
		page.getByRole("button", { name: /Resume live.*1 new/ }),
	).toBeVisible();
	await expect(events.locator("summary").first()).toContainText(
		"Progress update 150",
	);
	await page.getByRole("button", { name: /Resume live/ }).click();
	await expect(events.locator("details")).toHaveCount(100);
	await expect(events.locator("summary").first()).toContainText(
		"Progress update 251",
	);
	await expect(
		page.getByRole("button", { name: "Newer events", exact: true }),
	).toBeDisabled();
});

test("activity tabs and payload disclosures work from the keyboard", async ({
	page,
}) => {
	await mockDashboard(page);
	await page.goto("/#radar");
	const tools = page.getByRole("tab", { name: "Tool calls", exact: true });
	const raw = page.getByRole("tab", { name: "Raw events", exact: true });
	await tools.focus();
	await page.keyboard.press("ArrowRight");
	await expect(raw).toBeFocused();
	await expect(raw).toHaveAttribute("aria-selected", "true");
	const events = page.getByRole("region", { name: "Telemetry events" });
	await expect(events.locator("details")).toHaveCount(16);
	const summary = events.locator("summary").first();
	await summary.focus();
	await page.keyboard.press("Enter");
	await expect(
		page.getByLabel("Full payload for tool_started event 16"),
	).toBeVisible();
	await page.keyboard.press("Enter");
	await expect(
		page.getByLabel("Full payload for tool_started event 16"),
	).toBeHidden();
	await raw.focus();
	await page.keyboard.press("ArrowLeft");
	await expect(tools).toBeFocused();
	await expect(tools).toHaveAttribute("aria-selected", "true");
});
