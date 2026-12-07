import { defineConfig, devices } from "@playwright/test";

const nativeBackend = Boolean(process.env.STGRAPH_TEST_BINARY);
const baseURL = nativeBackend
	? "http://127.0.0.1:61131"
	: "http://127.0.0.1:4173";

export default defineConfig({
	testDir: "./tests/browser",
	fullyParallel: true,
	forbidOnly: !!process.env.CI,
	retries: process.env.CI ? 1 : 0,
	workers: 2,
	timeout: 45_000,
	reporter: [["list"], ["html", { open: "never" }]],
	use: {
		baseURL,
		launchOptions: {
			executablePath: process.env.PLAYWRIGHT_CHROMIUM_EXECUTABLE_PATH,
		},
		viewport: { width: 1440, height: 960 },
		colorScheme: "dark",
		reducedMotion: "reduce",
		trace: "retain-on-failure",
		screenshot: "only-on-failure",
	},
	projects: [{ name: "chromium", use: { ...devices["Desktop Chrome"] } }],
	webServer: {
		command: nativeBackend
			? "python ../../scripts/run-rust-ui-server.py"
			: "bun run preview --host 127.0.0.1 --port 4173 --strictPort",
		url: `${baseURL}/healthz`,
		reuseExistingServer: !nativeBackend && !process.env.CI,
		gracefulShutdown: nativeBackend
			? { signal: "SIGTERM", timeout: 35_000 }
			: undefined,
		timeout: 120_000,
	},
});
