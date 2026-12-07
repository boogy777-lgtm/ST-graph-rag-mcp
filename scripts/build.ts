import { spawnSync } from "node:child_process";
import { resolve } from "node:path";

const root = resolve(import.meta.dir, "..");
const python =
	process.env.PYTHON || (process.platform === "win32" ? "python" : "python3");
const result = spawnSync(
	python,
	[resolve(root, "scripts/build-rust.py"), ...process.argv.slice(2)],
	{
		cwd: root,
		stdio: "inherit",
		env: { ...process.env, BUN: process.execPath },
	},
);
if (result.error) console.error(result.error.message);
process.exitCode = result.status ?? 1;
