import { resolve } from "node:path";
import { parseArgs } from "node:util";
import { version } from "../../package.json";
import type { ExportStats } from "../obsidian/index.js";
import type { WorkspaceExportOptions } from "./obsidian-export.js";

export interface CliServices {
	serve(): Promise<void>;
	exportObsidian(options: WorkspaceExportOptions): Promise<ExportStats>;
	stdout(text: string): void;
	stderr(text: string): void;
}

interface Command {
	summary: string;
	usage: string;
	run(args: readonly string[], services: CliServices): Promise<void>;
}

function requireNoArguments(args: readonly string[], command: string): void {
	if (args.length > 0)
		throw new Error(`Unexpected argument for ${command}: ${args[0]}`);
}

async function runServe(
	args: readonly string[],
	services: CliServices,
): Promise<void> {
	requireNoArguments(args, "serve");
	await services.serve();
}

async function runExport(
	args: readonly string[],
	services: CliServices,
): Promise<void> {
	const { values, positionals } = parseArgs({
		args: [...args],
		options: {
			full: { type: "boolean", default: false },
			"no-mermaid": { type: "boolean", default: false },
		},
		strict: true,
		allowPositionals: true,
	});
	if (positionals.length !== 2) {
		throw new Error(
			"export-obsidian requires exactly <workspace> and <vault>.",
		);
	}
	const result = await services.exportObsidian({
		workspace: resolve(positionals[0]),
		vaultPath: resolve(positionals[1]),
		mode: values.full ? "full" : "incremental",
		includeMermaid: !values["no-mermaid"],
	});
	services.stdout(JSON.stringify(result, null, 2));
}

async function runHelp(
	args: readonly string[],
	services: CliServices,
): Promise<void> {
	if (args.length > 1) throw new Error("help accepts at most one command.");
	services.stdout(formatCliHelp(args[0]));
}

async function runVersion(
	args: readonly string[],
	services: CliServices,
): Promise<void> {
	requireNoArguments(args, "version");
	services.stdout(version);
}

const commands: Readonly<Record<string, Command>> = Object.freeze({
	serve: Object.freeze({
		summary:
			"Run the MCP server over stdio (default when no command is given).",
		usage: "serve",
		run: runServe,
	}),
	"export-obsidian": Object.freeze({
		summary: "Export an indexed workspace to an Obsidian vault.",
		usage: "export-obsidian <workspace> <vault> [--full] [--no-mermaid]",
		run: runExport,
	}),
	help: Object.freeze({
		summary: "Show command usage.",
		usage: "help [command]",
		run: runHelp,
	}),
	version: Object.freeze({
		summary: "Print the application version.",
		usage: "version",
		run: runVersion,
	}),
});

const aliases: Readonly<Record<string, string>> = Object.freeze({
	"--help": "help",
	"-h": "help",
	"--version": "version",
	"-v": "version",
});

function getCommand(name: string): Command {
	if (!Object.hasOwn(commands, name))
		throw new Error(`Unknown command: ${name}`);
	return commands[name];
}

export function formatCliHelp(name?: string): string {
	if (name) {
		const command = getCommand(name);
		return `Usage: st-graph-rag-mcp ${command.usage}\n\n${command.summary}`;
	}
	return [
		"Usage: st-graph-rag-mcp [command]",
		"",
		...Object.values(commands).flatMap((command) => [
			`  ${command.usage}`,
			`    ${command.summary}`,
		]),
		"",
		"Options: --help, -h; --version, -v",
	].join("\n");
}

export async function dispatchCli(
	argv: readonly string[],
	services: CliServices,
): Promise<number> {
	try {
		const [requested = "serve", ...args] = argv;
		const name = Object.hasOwn(aliases, requested)
			? aliases[requested]
			: requested;
		const command = getCommand(name);
		if (args.includes("--help") || args.includes("-h")) {
			services.stdout(formatCliHelp(name));
			return 0;
		}
		await command.run(args, services);
		return 0;
	} catch (error) {
		services.stderr(
			`[st-graph-rag-mcp] ${error instanceof Error ? error.message : String(error)}`,
		);
		return 1;
	}
}
