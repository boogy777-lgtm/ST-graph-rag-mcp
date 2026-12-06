import { createHash } from "crypto";
import { readFileSync } from "fs";
import { relative } from "path";
import { pathToFileURL } from "url";
import { extractComments } from "../comment-stripper";

export interface PrepareResult {
	filePath: string;
	relativePath: string;
	uri: string;
	originalContent: string;
	hash: string;
	comments: string[];
}

export interface SourceSnapshot {
	content: string;
	hash: string;
}

export function readSourceSnapshot(filePath: string): SourceSnapshot {
	const content = readFileSync(filePath, "utf8");
	return {
		content,
		hash: createHash("sha256").update(content).digest("hex"),
	};
}

export function prepareStage(
	filePath: string,
	workspaceDir: string,
	snapshot: SourceSnapshot = readSourceSnapshot(filePath),
): PrepareResult {
	const relativePath = relative(workspaceDir, filePath);
	const originalContent = snapshot.content;
	const hash = snapshot.hash;
	const comments = extractComments(originalContent);
	const uri = pathToFileURL(filePath).href;

	return {
		filePath,
		relativePath,
		uri,
		originalContent,
		hash,
		comments,
	};
}
