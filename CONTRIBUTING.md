# Contributing to RhythmSync

## Local development

Use Windows with Git, Node.js 24 LTS and npm, stable Rust via rustup, Microsoft C++ Build Tools with the Desktop development with C++ workload, and the WebView2 Runtime. See the [Tauri prerequisites](https://v2.tauri.app/start/prerequisites/) for setup details.

Run these commands from the repository root.

```sh
npm ci
npm run app
```

Run the same checks as CI before opening a pull request. TypeScript checking is also available on its own.

```sh
cargo test --workspace
npm test
npm run build
npx tsc --noEmit
```

Use `npm run tauri build` to build the Windows installer.

## Code ownership

- `crates/core/` owns deterministic parsing, replay reconstruction, analysis and coaching calculations. Keep it independent of Tauri and React.
- `src-tauri/` owns IPC validation, SQLite persistence, import, backups and integration with the operating system and Quaver. Authorize operations and validate paths at the native boundary.
- `src/` owns presentation, interaction and client-side state. Keep IPC types and wrappers in `src/lib/api.ts` aligned with the native commands.
- `tests/` covers frontend helpers and components. Rust tests belong alongside their owning crate. See the [architecture guide](docs/ARCHITECTURE.md) for the system map.

## Pull request checklist

- [ ] Describe the behavior change and how you verified it.
- [ ] Add a regression test for changed behavior where practical and run the checks above.
- [ ] Check keyboard interaction and accessible names for changed UI controls.
- [ ] Keep Quaver-derived source notices intact and record attribution for any new third-party material.
- [ ] Use synthetic fixtures where possible. If a real fixture is necessary, document its source and permission to redistribute it, then remove account identifiers and other personal metadata before adding it.
- [ ] Keep private replays, charts, skins, databases, backups, credentials and absolute local paths out of commits and public attachments. Redact screenshots and logs before sharing them.
