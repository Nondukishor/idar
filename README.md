# IDAR — Is Desk Auth Risk

See [Mac App Store preparation](docs/mac-store.md) and run `pnpm run store:check` for missing release inputs.

macOS development build with opt-in enrollment and monitoring. Real protection
can hide selected apps and lock the Mac. **Dry run** uses live camera checks
and simulates those actions. **Run simulation** uses synthetic observations.
Previously enabled protection can resume at launch. Thresholds are experimental.

See [macOS setup and recovery](docs/adr/0016-macos-milestone-a.md). If you
saved apps before Milestone A, verify and save them again in Settings before
starting Balanced protection. Choose a camera there if you have several.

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
notarization require separate configuration. See the [Mac release checks](docs/mac-distribution.md)
and [privacy, hardware limitations and removal guide](docs/mac-privacy.md).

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
