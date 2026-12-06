import { type CliServices, dispatchCli } from "./commands.js";
import { exportWorkspaceToObsidian } from "./obsidian-export.js";
import { serveMcp } from "./serve.js";

export { type CliServices, formatCliHelp } from "./commands.js";
export {
	exportWorkspaceToObsidian,
	type WorkspaceExportOptions,
} from "./obsidian-export.js";

const services: CliServices = Object.freeze({
	serve: serveMcp,
	exportObsidian: exportWorkspaceToObsidian,
	stdout: (text: string) => console.log(text),
	stderr: (text: string) => console.error(text),
});

export function runCli(
	argv: readonly string[],
	dependencies: CliServices = services,
): Promise<number> {
	return dispatchCli(argv, dependencies);
}
