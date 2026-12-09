import { expect, type Page } from "@playwright/test";
import type { TelemetryEvent } from "./fixtures.js";

export interface Control {
	label: string;
	rect: [number, number, number, number];
	hit_rect: [number, number, number, number];
	enabled: boolean;
	focused: boolean;
}

export interface Snapshot {
	page: string;
	theme: string;
	controls: Control[];
	texts: string[];
	visibleNodes: number;
	visibleEdges: number;
	layoutActive: boolean;
	graphZoom: number;
	graph: {
		query: string;
		node_type: string;
		display: string;
		selected_id: string | null;
	};
	activity: { query: string; mode: string; kinds: string[] };
	paused: boolean;
	rawPage: number;
	pendingEvents: number;
	confirmationOpen: boolean;
	frames: number;
	pixelsPerPoint: number;
	model: {
		telemetry: {
			events: TelemetryEvent[];
			connection: { status: string };
			index_run: { status: string; failed_files: number } | null;
			runtime: { kind: string; version: string } | null;
		};
		graph: {
			data: unknown;
			error: string | null;
			loading: boolean;
			updated_at: number | null;
			revision: number;
			stale: boolean;
			no_workspace: boolean;
		};
		action: {
			pending: unknown;
			awaiting_progress: boolean;
			notice: { message: string } | null;
		};
		probe: { data: { ok: boolean } | null };
	};
}

declare global {
	interface Window {
		stgraph?: { inspect(): string; has_panicked(): boolean };
	}
}

export async function snapshot(page: Page): Promise<Snapshot> {
	return page.evaluate(() => {
		if (!window.stgraph) throw new Error("Rust dashboard has not started");
		if (window.stgraph.has_panicked())
			throw new Error("Rust dashboard panicked");
		return JSON.parse(window.stgraph.inspect());
	});
}

export async function waitForLayoutIdle(page: Page) {
	await expect
		.poll(async () => (await snapshot(page)).layoutActive, { timeout: 15_000 })
		.toBe(false);
}

export async function browserPoint(page: Page, x: number, y: number) {
	const scale = await page.evaluate(() => window.devicePixelRatio || 1);
	const state = await snapshot(page);
	const factor = state.pixelsPerPoint / scale;
	return { x: x * factor, y: y * factor };
}

export async function openDashboard(page: Page, path = "/#radar") {
	const parts = path.split("#");
	const base = `${parts[0]}${parts[0].includes("?") ? "&" : "?"}inspect=1`;
	await page.goto(`${base}#${parts[1] ?? "radar"}`);
	await page.waitForFunction(() => window.stgraph !== undefined, undefined, {
		timeout: 60_000,
	});
	await expect
		.poll(async () => (await snapshot(page)).controls.length)
		.toBeGreaterThan(0);
}

export async function control(
	page: Page,
	label: string | RegExp,
): Promise<Control> {
	const state = await snapshot(page);
	const size = page.viewportSize();
	const found = state.controls
		.filter(
			(item) =>
				(typeof label === "string"
					? item.label === label
					: label.test(item.label)) &&
				item.hit_rect[2] > 0 &&
				item.hit_rect[3] > 0 &&
				item.hit_rect[0] >= 0 &&
				item.hit_rect[1] >= 0 &&
				(!size ||
					(item.hit_rect[0] < size.width && item.hit_rect[1] < size.height)),
		)
		.at(-1);
	if (!found)
		throw new Error(
			`Visible canvas control not found: ${label}. Available: ${state.controls.map((item) => item.label).join(", ")}`,
		);
	return found;
}

export async function graphNode(page: Page, label: string): Promise<Control> {
	const state = await snapshot(page);
	const canvas = state.controls.find((item) => item.label === "Graph canvas");
	if (!canvas) throw new Error("Visible graph canvas not found");
	const [left, top, width, height] = canvas.hit_rect;
	const node = state.controls.find((item) => {
		const [x, y, w, h] = item.hit_rect;
		return (
			item.label === label &&
			w > 0 &&
			h > 0 &&
			x + w / 2 >= left &&
			x + w / 2 <= left + width &&
			y + h / 2 >= top &&
			y + h / 2 <= top + height
		);
	});
	if (!node) throw new Error(`Visible graph node not found: ${label}`);
	return node;
}

export async function reveal(page: Page, label: string | RegExp) {
	const size = page.viewportSize();
	if (!size) throw new Error("A viewport is required to scroll the canvas");
	await expect
		.poll(async () => {
			try {
				await control(page, label);
				return true;
			} catch {
				const state = await snapshot(page);
				const item = state.controls
					.filter((item) =>
						typeof label === "string"
							? item.label === label
							: label.test(item.label),
					)
					.at(-1);
				if (!item) return false;
				const scale = await page.evaluate(() => window.devicePixelRatio || 1);
				const factor = state.pixelsPerPoint / scale;
				const centerX = (item.rect[0] + item.rect[2] / 2) * factor;
				const centerY = (item.rect[1] + item.rect[3] / 2) * factor;
				await page.mouse.move(
					Math.max(24, Math.min(size.width - 24, centerX)),
					size.height / 2,
				);
				await page.mouse.wheel(
					0,
					Math.sign(centerY - size.height / 2) * size.height * 0.4,
				);
				return false;
			}
		})
		.toBe(true);
}

export async function click(page: Page, label: string | RegExp) {
	await expect
		.poll(async () => {
			try {
				return (await control(page, label)).enabled;
			} catch {
				return false;
			}
		})
		.toBe(true);
	const item = await control(page, label);
	const point = await browserPoint(
		page,
		item.hit_rect[0] + item.hit_rect[2] / 2,
		item.hit_rect[1] + item.hit_rect[3] / 2,
	);
	await page.mouse.click(point.x, point.y);
}

export async function fill(page: Page, label: string, value: string) {
	await click(page, label);
	await expect
		.poll(async () => (await control(page, label)).focused)
		.toBe(true);
	await page.keyboard.press("ControlOrMeta+A");
	await page.keyboard.insertText(value);
}

export async function text(page: Page, expression: string | RegExp) {
	await expect
		.poll(async () => (await snapshot(page)).texts.join("\n"))
		.toMatch(
			typeof expression === "string"
				? new RegExp(expression.replace(/[.*+?^${}()|[\]\\]/g, "\\$&"))
				: expression,
		);
}

export async function disabled(page: Page, label: string, value = true) {
	await expect
		.poll(async () => (await control(page, label)).enabled)
		.toBe(!value);
}
