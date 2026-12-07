---
paths: ["**/*.st", "**/*.pou", "crates/stgraph-core/src/facts.rs", "crates/stgraph-core/src/extraction/**/*.rs"]
topic: st-pou-types
---
# ST facts and source positions

- Trust symbols define discovered entities. Preserve the existing mapping for PROGRAM, FUNCTION_BLOCK, FUNCTION, METHOD, INTERFACE, PROPERTY, ENUM_MEMBER and other captured symbol kinds; do not restrict it to four POU types.
- `TYPE ... END_TYPE` definitions populate typed facts. Preserve enum/struct/alias semantics and existing child ownership; adding richer fields or variable lists requires a deliberate extraction-contract change.
- Preserve variable direction/type/default semantics from the captured extractor. Typed directions include VAR, VAR_INPUT, VAR_OUTPUT, VAR_IN_OUT, VAR_TEMP, VAR_GLOBAL, VAR_EXTERNAL and VAR_CONSTANT; do not invent declarations for unsupported syntax.
- Mask block comments `(* ... *)`, line comments and literals without shifting source positions. Keep the original source for LSP and export, including BOM, CRLF and non-BMP characters.
- LSP positions are zero-based UTF-16; stored/public source lines are one-based. Convert through the source snapshot, never byte-count a Unicode column or clamp an invalid range silently.
- Keep version-1 deterministic IDs and lexical/semantic call precedence. Qualified identity redesign and full CASE state extraction are separate model changes, not runtime-migration shortcuts.

References: `crates/stgraph-core/src/facts.rs`, `source.rs`, `extraction/`, `test/fixtures/rust-migration/`, `docs/RUST-R1-TARGET-CONTRACT.md`.
