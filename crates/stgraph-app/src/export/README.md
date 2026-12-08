# Rust Obsidian export

`export(&DbHandle, &Path, ExportOptions, CancellationToken)` is the shared adapter for the workspace mutation coordinator. It acquires a vault file lock, finishes a pending publication, obtains one owned `GraphSnapshot` from the store, and releases the store transaction before source capture, rendering, or page publication. It does not initialize Trust or run indexing.

## Snapshot and rendering

Each referenced source file is read once with cancellation checkpoints, validated as a regular file, and checked against its indexed decoded UTF-8 SHA256. The per-file budget is 4 MiB, matching the indexing runtime. Missing, changed, or oversized source returns `SourceConflict`. Captured decoded sources and their line indexes have a 256 MiB budget. A change after capture cannot change the render or recovery bytes.

Askama renders typed POU, TYPE, and index models. POU pages preserve metadata, inheritance, variable direction/name ordering, outgoing and incoming calls, source excerpts, and empty messages. TYPE pages preserve stored enum/field definitions and raw/null fallback; fields absent from storage are not invented. `USES_TYPE` supplies type usage links. Every stored POU kind gets a page; kinds outside the four original index groups appear in **Other POUs**. The optional Mermaid graph retains the first 200 calls without truncating exported pages or the graph snapshot.

Indexes for identities, variable owners, calls, and type usages are built once from the owned graph. Source line offsets are built once per captured file. Rendering does not issue a database query or scan every relationship for each page.

Preflight retains up to 16 MiB of rendered allocation capacity for pages that need publication. The publisher consumes these exact bytes instead of rendering them again; overflow pages are rendered again from the same immutable snapshot and checked against the preflight hash. Unchanged entity pages do not enter this buffer. This is bounded reuse within one export, not a persistent render cache: every request still validates source bytes and hashes each current target to detect missing or edited pages.

The ordinary-page golden files were captured from the Bun 1.4.5 templates at `f01737183274778a2845e57c3a7043597e8eb6c4`, with the declared changes applied: JSON-quoted YAML/frontmatter v2, links resolved through the shared identity mapping, and TYPE usage projection. Their remaining sections, line ordering, fences, and trailing newlines are compared byte for byte.

## Names and ordering

Manifest v1 pins identity-to-page mappings after publication. Portable unique ASCII names retain their bare filename. Other UTF-8 bytes use `%HH`; reserved, colliding, dotted, empty, trailing-dot, or overlong basenames receive the full SHA256 of `kind + NUL + stableId`. Prefix truncation preserves complete `%HH` escapes. Case-insensitive collisions are detected before publication. Adding a colliding entity does not rename a previously published page.

Frontmatter v2 JSON-quotes string fields and tags. Unique ordinary names retain `[[name]]`. Other links use the same relative path as the publisher and a representable display alias. Names with wiki syntax or control characters use an escaped Markdown label and percent-encoded relative URL.

**D-EXPORT-ORDER:** the names-v2 index and link sets use deterministic UTF-16 lexical ordering. This deliberately replaces the baseline index's ambient JavaScript `localeCompare` ordering, which depends on the host locale. A focused fixture includes ASCII case differences, accented Latin, Cyrillic, emoji, and escaped names. No ICU runtime or locale-dependent native library is required.

## Publication and recovery

Publication uses batches of at most 64 entries and 16 MiB of staged page bytes. The typed intent records the prior and desired hashes, an explicit `Absent` or `Hash` precondition, stable page identity, staging path, and manifest updates. The complete staging files and intent are synchronized before any target changes. A page is published through a fresh same-directory `NamedTempFile`; a new target uses `persist_noclobber`, and replacement never deletes the existing page first.

Each staging file is created with `create_new` inside the fresh private run directory, written completely, and synchronized before the intent can be published. Unix staging retains private `0600` permissions and directory synchronization. Staging needs no temporary-file rename: without the durable intent it is unpublished recovery material, and an interrupted or incomplete orphan cannot confer ownership or change a target. This removes a staging rename and the second Windows file synchronization; target, intent, manifest, and cache publication still use the existing atomic-write protocol. A staging write or file-synchronization failure returns its original error and attempts to remove only the newly created incomplete staging file.

An existing page without manifest ownership is a conflict even when its bytes equal the desired render. A legacy cache does not confer ownership. Incremental export repairs missing owned pages and rejects unexpected existing edits. Full export can replace an owned page after recording its currently observed hash, including an unchanged page.

Recovery runs before a new database snapshot or source read. With the base manifest revision, an already desired target is complete; otherwise its recorded precondition must still match and its staged bytes must be available and valid. Unexpected disappearance or a later edit conflicts even for a full intent. With the next manifest revision, recovery restores the derived cache and finishes cleanup without rewriting pages or requiring already cleaned staging files. Invalid revisions, forged ownership claims, corrupted journals, and damaged required staging remain explicit conflicts.

The manifest is published after all batch pages, then the compatible `{entityId: {hash, timestamp}}` cache. The manifest has a 128 MiB budget, validated before a target can be published. Staging and intent cleanup happens after both checkpoints. Removed entities retain their pages and ownership records; their inactive records leave the compatible cache. A new run's statistics count its actual page writes and skips, excluding work completed while recovering the preceding run.

Intent validation prepares and serializes the next manifest once; publication consumes that verified result. A session remembers the hash of the manifest bytes it validated. Before replacing the manifest it still reads the file completely; identical bytes avoid repeated JSON decoding and validation. Different bytes take the complete semantic comparison path, so equivalent formatting remains accepted while changed, invalid, missing, or non-regular manifests retain the previous conflict behavior. Unchanged `ManifestPage` records are omitted from publication batches. The index and compatible cache are still written on every successful export as required by the external contract.

The lock file remains in place between runs. Its guard explicitly unlocks on ordinary drop; process exit also releases the operating-system lock. This coordinates cooperating exporters. The protocol is a process-crash recovery contract, not a whole-vault transaction, a compare-and-swap against an external editor, or a claim of universal power-loss durability. Files are synchronized on both supported platforms; parent-directory synchronization is additionally performed on Unix.

Unix atomic writes synchronize completed temporary-file contents before `persist` and the containing directory afterward. The redundant second file synchronization was removed: pinned `tempfile` 3.27.0 uses rename or link/unlink without further content writes. Windows retains both file synchronizations because its `persist` implementation changes `FILE_ATTRIBUTE_TEMPORARY` to `FILE_ATTRIBUTE_NORMAL` before `MoveFileExW`. The staging/intent/page/manifest/cache ordering and recovery checkpoints are unchanged. Implementation references: [Unix persist](https://docs.rs/tempfile/3.27.0/src/tempfile/file/imp/unix.rs.html), [Windows persist](https://docs.rs/tempfile/3.27.0/src/tempfile/file/imp/windows.rs.html).

## Verification

Run `cargo test -p stgraph-app --lib export::tests`. The suite covers full/incremental counts, unchanged full rewrites, missing-page repair, manual edits, unowned and legacy targets, retained deleted entities, name adversaries, immutable source capture, source mismatch/missing/oversize, quoted YAML, deterministic ordering, ordinary-template goldens, definition shapes, source fences, and the 200-call display limit.

Publication tests interrupt before intent, after intent, between pages, after manifest, after cache, and during cleanup. They exercise absent and existing targets, accepted full-mode manual content, a second edit, unexpected deletion, staging loss/corruption, forged metadata-only ownership, unexpected revisions, and cache repair after committed manifest. A subprocess exits at five durable checkpoints to verify process-level lock release and recovery of the original staged bytes. These same tests run under the Windows and Linux test jobs; the local implementation run was executed on Linux.
