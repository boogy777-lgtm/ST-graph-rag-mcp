---
paths: ["src/ui/**/*.ts", "src/ui/**/*.tsx", "src/ui/**/*.js", "src/ui/**/*.json"]
topic: ui-typescript
---
# Dashboard TypeScript

- Scope is `src/ui`: React/Vite browser code, UI tests and build configuration. The backend is Rust; do not add a Bun server, SQLite driver or backend runtime dependency here.
- Use strict TypeScript and ESM. Follow `src/ui/tsconfig.json` with bundler module resolution and existing import style; do not impose backend `.js` barrel imports on browser modules.
- Follow the actual formatter configuration (tabs, double quotes and semicolons in `biome.json`). Do not introduce a competing formatter or package-manager lockfile.
- Use `src/ui/package.json` commands and `bun install --frozen-lockfile`. Build real assets with `bun run build`; do not hand-edit `dist` or provide fake embedded assets.
- Keep public node/edge IDs stable, retain telemetry schema/stream IDs and handle reset/gap controls explicitly. Preserve accessible labels, keyboard behavior and bounded client state.
- Verify state logic with `test:unit` and changed browser flows with `test:e2e` against the native app/Trust executables. Report a missing browser as infrastructure failure.

References: `src/ui/package.json`, `src/ui/tsconfig.json`, `src/ui/playwright.config.ts`, `.github/workflows/rust-ci.yml`.
