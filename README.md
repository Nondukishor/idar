# FaceSentinel

Development shell with protection disabled. No camera, enrollment,
model inference or system lock is connected.

Use stable Rust with rustfmt and Clippy, Node 26, npm and Tauri 2 native build prerequisites.
Run from the repository root.

```sh
npm --prefix frontend ci
npm --prefix frontend run desktop -- dev
```

For a debug executable without launching the UI, run
`npm --prefix frontend run desktop -- build --debug --no-bundle`.
See [progress](PROGRESS.md) for checks and [the specification](plan.md) for scope.

See [Phase 1 diagnostics](docs/phase1.md) for the standalone YuNet comparison and opt-in Windows camera probe.

[Phase 2 development checks](docs/phase2.md) cover synthetic SFace parity, offline evaluation and Windows enrollment validation.

[Phase 3 verification](docs/phase3.md) covers mock policy tests and separate opt-in Windows session diagnostics.
