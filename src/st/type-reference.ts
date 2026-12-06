const BUILTIN_TYPES = new Set([
	"BOOL",
	"BYTE",
	"WORD",
	"DWORD",
	"LWORD",
	"SINT",
	"INT",
	"DINT",
	"LINT",
	"USINT",
	"UINT",
	"UDINT",
	"ULINT",
	"REAL",
	"LREAL",
	"STRING",
	"WSTRING",
	"CHAR",
	"WCHAR",
	"TIME",
	"LTIME",
	"DATE",
	"LDATE",
	"TOD",
	"LTOD",
	"TIME_OF_DAY",
	"LTIME_OF_DAY",
	"DT",
	"LDT",
	"DATE_AND_TIME",
	"LDATE_AND_TIME",
	"ANY",
	"ANY_INT",
	"ANY_NUM",
	"ANY_REAL",
	"ANY_BIT",
	"ANY_STRING",
	"ANY_DATE",
]);

export function namedType(declaration: string): string | undefined {
	let type = declaration.split(":=", 1)[0].replace(/;\s*$/, "").trim();
	while (true) {
		const unwrapped = type
			.replace(
				/^(?:ARRAY\s*\[[^\]]*\]\s*OF|POINTER\s+TO|REFERENCE\s+TO)\s*/i,
				"",
			)
			.trim();
		if (unwrapped === type) break;
		type = unwrapped;
	}
	if (!/^[A-Za-z_][A-Za-z0-9_]*(?:\.[A-Za-z_][A-Za-z0-9_]*)*$/.test(type))
		return undefined;
	return BUILTIN_TYPES.has(type.toUpperCase()) ? undefined : type;
}
