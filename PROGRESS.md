# Phase 0 — 2026-12-15

Implemented the six Rust libraries, mock contracts and integration tests,
Tauri 2 shell, React UI, locked dependencies, schema, ADR and CI.
The existing folder is the workspace root. No model assets or live adapters.

## Passed locally on Apple Silicon macOS

- `cargo fmt --all -- --check`
- `cargo clippy --workspace --all-targets -- -D warnings`
- `cargo test --workspace` (3 tests covering vectors, mock session and lock failure)
- From frontend, `npm run lint`, `npm test` (2 schema tests), `npm run build` (includes typecheck)
- `npm --prefix frontend run desktop -- build --debug --no-bundle` produced target/debug/facesentinel.

Registry access resolved an offline dependency issue. Installed rustfmt and
Clippy. The Tauri CLI required macOS file watching outside the sandbox.
Corrected the hook working directory and verified the rebuild.

## Pending

Windows and clean hosted CI runs remain unverified. No GUI smoke test,
camera access or OS lock test performed. The identifier dev.facesentinel.desktop
is provisional. Git uses a per-commit local Codex identity because none was configured.

Next in Phase 1, define device selection and a bounded latest-frame queue.
Test stale, reordered and disconnected streams with synthetic frames before
consented hardware testing. Verify YuNet provenance and preprocessing before inference.
