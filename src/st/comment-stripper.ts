function mask(text: string): string {
	return text.replace(/[^\r\n]/g, " ");
}

function transformSource(
	code: string,
	maskStrings: boolean,
	keepAttributes: boolean,
): { text: string; comments: string[] } {
	const parts: string[] = [];
	const comments: string[] = [];
	let copied = 0;
	let i = 0;
	while (i < code.length) {
		const start = i;
		const char = code[i];
		const next = code[i + 1];
		if (char === "'" || char === '"') {
			const quote = char;
			i++;
			while (i < code.length) {
				if (code[i] === "$") {
					i += 2;
					continue;
				}
				if (code[i] === quote) {
					if (code[i + 1] === quote) {
						i += 2;
						continue;
					}
					i++;
					break;
				}
				i++;
			}
			if (maskStrings) {
				parts.push(code.slice(copied, start), mask(code.slice(start, i)));
				copied = i;
			}
			continue;
		}
		if (char === "/" && next === "/") {
			i = code.indexOf("\n", i);
			if (i < 0) i = code.length;
			comments.push(code.slice(start + 2, i).trim());
		} else if (char === "(" && next === "*") {
			let depth = 1;
			i += 2;
			while (i < code.length && depth > 0) {
				if (code[i] === "(" && code[i + 1] === "*") {
					depth++;
					i += 2;
				} else if (code[i] === "*" && code[i + 1] === ")") {
					depth--;
					i += 2;
				} else i++;
			}
			comments.push(code.slice(start + 2, depth === 0 ? i - 2 : i).trim());
		} else if (char === "{") {
			i = code.indexOf("}", i + 1);
			i = i < 0 ? code.length : i + 1;
			if (keepAttributes && /^\{\s*attribute\b/i.test(code.slice(start, i)))
				continue;
		} else {
			i++;
			continue;
		}
		parts.push(code.slice(copied, start), mask(code.slice(start, i)));
		copied = i;
	}
	parts.push(code.slice(copied));
	return { text: parts.join(""), comments };
}

export function stripComments(code: string): string {
	return transformSource(code, false, true).text;
}

export function maskNonCode(code: string): string {
	return transformSource(code, true, false).text;
}

export function extractComments(code: string): string[] {
	return transformSource(code, false, true).comments;
}
