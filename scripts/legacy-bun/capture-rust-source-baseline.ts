import { spawnSync } from "node:child_process";
import { createHash } from "node:crypto";
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { readSourceSnapshot } from "../src/st/pipeline/index.js";

const root = resolve(import.meta.dir, "..");
const baseline = "85296773d02bd1dd9ac0df482e27b785be55faa1";
const readerPath = "src/st/pipeline/prepare-stage.ts";
const sourceComparison = spawnSync(
	"git",
	["diff", "--quiet", baseline, "--", readerPath],
	{ cwd: root },
);
if (sourceComparison.status !== 0) {
	throw new Error("Source reader differs from the pinned Bun baseline");
}
const sha256 = (value: string | Buffer) =>
	createHash("sha256").update(value).digest("hex");
const inputs: [string, Buffer][] = [
	["empty", Buffer.alloc(0)],
	["ascii", Buffer.from("PROGRAM Main\nEND_PROGRAM")],
	["lf-empty-lines", Buffer.from("a\n\nb\n")],
	["crlf", Buffer.from("a\r\n\r\nb\r\n")],
	["bare-cr", Buffer.from("a\rb\r")],
	["utf8-bom", Buffer.from("\uFEFFPROGRAM Main\r\nEND_PROGRAM")],
	["bom-only", Buffer.from("\uFEFF")],
	["double-bom", Buffer.from("\uFEFF\uFEFFx")],
	["interior-bom", Buffer.from("a\uFEFFb")],
	["cyrillic", Buffer.from("ПРОГРАММА\nНасос")],
	["astral-crlf", Buffer.from("\uFEFFА😀Z\r\nб\n")],
	["combining", Buffer.from("e\u0301\r\nЁ")],
	["unicode-separators", Buffer.from("a\u2028b\u2029c")],
	["nul", Buffer.from([0x61, 0x00, 0x62, 0x0a])],
	["invalid-continuations", Buffer.from([0x80, 0xbf])],
	["invalid-leads", Buffer.from([0xff, 0xfe, 0xf8, 0xfc])],
	["overlong-two", Buffer.from([0xc0, 0xaf])],
	["overlong-three", Buffer.from([0xe0, 0x80, 0xaf])],
	["overlong-four", Buffer.from([0xf0, 0x80, 0x80, 0xaf])],
	["surrogate-high", Buffer.from([0xed, 0xa0, 0x80])],
	["surrogate-low", Buffer.from([0xed, 0xbf, 0xbf])],
	["above-unicode", Buffer.from([0xf4, 0x90, 0x80, 0x80])],
	["truncated-two", Buffer.from([0xc2])],
	["truncated-three", Buffer.from([0xe2, 0x82])],
	["truncated-four", Buffer.from([0xf0, 0x90, 0x80])],
	["truncated-bom", Buffer.from([0xef, 0xbb])],
	["interrupted-scalar", Buffer.from([0xf0, 0x9f, 0x41, 0x80])],
	["restarted-scalar", Buffer.from([0xc2, 0xc2, 0xa9])],
	[
		"unicode-boundaries",
		Buffer.from("\u0080\u07FF\u0800\uFFFF\u{10000}\u{10FFFF}"),
	],
	["all-byte-values", Buffer.from(Array.from({ length: 256 }, (_, i) => i))],
	["replacement-byte-80", Buffer.from([0x80])],
	["replacement-byte-ff", Buffer.from([0xff])],
	["replacement-character", Buffer.from("�")],
	["revision-before", Buffer.from("PROGRAM Main\nvalue := 1;\nEND_PROGRAM")],
	["revision-after", Buffer.from("PROGRAM Main\nvalue := 2;\nEND_PROGRAM")],
];

function positions(text: string) {
	const result: { byteOffset: number; line: number; character: number }[] = [];
	let byteOffset = 0;
	let line = 0;
	let character = 0;
	let index = 0;
	while (index <= text.length) {
		result.push({ byteOffset, line, character });
		if (index === text.length) break;
		if (text[index] === "\r" && text[index + 1] === "\n") {
			index += 2;
			byteOffset += 2;
			line++;
			character = 0;
		} else if (text[index] === "\n") {
			index++;
			byteOffset++;
			line++;
			character = 0;
		} else {
			const scalar = String.fromCodePoint(text.codePointAt(index)!);
			index += scalar.length;
			byteOffset += Buffer.byteLength(scalar, "utf8");
			character += scalar.length;
		}
	}
	return result;
}

const temporary = mkdtempSync(join(tmpdir(), "st-rust-source-"));
try {
	const cases = inputs.map(([name, rawBytes]) => {
		const path = join(temporary, `${name}.st`);
		writeFileSync(path, rawBytes);
		const snapshot = readSourceSnapshot(path);
		return {
			name,
			rawHex: rawBytes.toString("hex"),
			rawSha256: sha256(rawBytes),
			text: snapshot.content,
			textSha256: snapshot.hash,
			utf16Units: Array.from({ length: snapshot.content.length }, (_, i) =>
				snapshot.content.charCodeAt(i),
			),
			positions: positions(snapshot.content),
		};
	});
	const result = {
		formatVersion: 1,
		baselineRevision: baseline,
		reader: {
			path: readerPath,
			sha256: sha256(readFileSync(join(root, readerPath))),
		},
		runtime: {
			bun: Bun.version,
			platform: process.platform,
			architecture: process.arch,
		},
		captureMode:
			"Actual readSourceSnapshot file reads through the public pipeline module",
		sourceComparison: "Reader source identical to pinned baseline",
		positionOracle:
			"JavaScript UTF-16 code units; LF and CRLF line boundaries; bare CR is a character",
		cases,
	};
	const output =
		process.argv[2] ??
		join(root, "test/fixtures/rust-migration/source-snapshots.json");
	writeFileSync(output, JSON.stringify(result, null, 2) + "\n");
	process.stdout.write(
		`Captured ${cases.length} source decoding/hash cases to ${output}\n`,
	);
} finally {
	rmSync(temporary, { recursive: true, force: true });
}
