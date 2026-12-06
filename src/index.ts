import { runCli } from "./cli/index.js";

if (import.meta.main) {
	process.exitCode = await runCli(process.argv.slice(2));
}
