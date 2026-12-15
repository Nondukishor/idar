# FaceSentinel

Phase 0 development shell. Protection is disabled. No camera, enrollment,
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
