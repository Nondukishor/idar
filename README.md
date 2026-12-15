# FaceSentinel

Development dashboard with automatic protection disabled. **Run simulation**
uses synthetic observations and a mock locker. **Lock now** on Windows
requests a real system lock. Live enrollment and monitoring are unavailable.

Use stable Rust with rustfmt and Clippy, Node 26, npm and Tauri 2 native build prerequisites.
Run from the repository root.

```sh
npm --prefix frontend ci
npm --prefix frontend run desktop -- dev
```

To build a local macOS disk image, install the frontend dependencies once
with `npm --prefix frontend ci`, then run this from the repository root on macOS.

```sh
pnpm run tauri build -- --bundles dmg
```

The root script uses the Tauri CLI pinned in the frontend lockfile. Find the
disk image in `target/release/bundle/dmg/`. Distribution signing and
notarization require separate configuration.

For a debug executable without launching the UI, run
`npm --prefix frontend run desktop -- build --debug --no-bundle`.
See [progress](PROGRESS.md) for checks and [the specification](plan.md) for scope.

See [Phase 1 diagnostics](docs/phase1.md) for the standalone YuNet comparison and opt-in Windows camera probe.

[Phase 2 development checks](docs/phase2.md) cover synthetic SFace parity, offline evaluation and Windows enrollment validation.

[Phase 3 verification](docs/phase3.md) covers mock policy tests and separate opt-in Windows session diagnostics.

[Phase 4 desktop guide](docs/phase4.md) covers setup, tray controls, local data and the manual test checklist.

[Phase 5 reference checks](docs/phase5.md) cover the MiniFASNet V2 conversion, synthetic parity and offline presentation attack report.

[Phase 6 privacy shield](docs/phase6.md) covers verified app selection,
meeting simulations and a separate opt-in Windows visual preview.
