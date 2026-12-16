# FaceSentinel macOS release qualification

The permanent identifier is `dev.facesentinel.desktop`. Keep it and the
Developer ID team stable across upgrades. See [privacy, supported hardware
and removal](mac-privacy.md) and the [Mac stability protocol](mac-stability.md).
A successful local DMG build alone does not qualify a release.

## Reproducible checks

Use a clean checkout of the candidate commit on the target architecture.
Run the workspace checks in [.github/workflows/checks.yml](../.github/workflows/checks.yml)
and the [dependency audit](../.github/workflows/audit.yml). Capture the
commit, architecture, OS, audit logs and any ignored tests. The Mac CI job
uses a local, unapproved build and uploads only notices. Keep biometric
trials and signing secrets out of CI.

```sh
npm --prefix frontend ci
CI=true pnpm run tauri build -- --bundles dmg
python3 -IB scripts/mac_package.py inspect target/release/bundle/dmg/FaceSentinel_*.dmg
python3 -IB scripts/release.py preflight
```

Pass one explicit DMG if multiple builds exist. Inspection is intended for
your own build on the same machine and revision. It compares files with
the trusted staging directory before loading the library from the read-only
mount. It runs synthetic detections, embedding and liveness inference with
Cargo offline. It cannot prove a clean-machine install. The preflight exits
nonzero for a development build. To inspect a mounted app, set FS_MAC_APP
to its .app path. The target defaults to the native Mac architecture.
Windows checks use `--target x86_64-pc-windows-msvc` and are deferred.

The app includes LICENSE, PRIVACY.md, build.json, sbom.cdx.json and
THIRD-PARTY-NOTICES.txt under Contents/Resources/release. Check
target/release-notices/<target>/missing-license-text.txt and review the
[supplemental sources](../packaging/macos/licenses/SOURCES.md). Review
permission to distribute the exact converted MiniFASNet weights before
changing the pending manifest entry. A manifest change invalidates the
old evaluation pin. Revalidate the profile and evidence before shipping.

## Signed candidate

1. Complete [held-out review](mac-evaluation.md). Set FS_MAC_PROFILE,
   FS_MAC_EVALUATION and FS_LIVENESS_BANDS to absolute paths. Set
   FS_MAC_DISTRIBUTION=1. These values must remain available during
   preflight. Never include raw evaluation files in the package.
2. Install the intended Developer ID Application certificate and private
   key in the signing account. Verify the identity with
   `security find-identity -v -p codesigning`. Set APPLE_SIGNING_IDENTITY
   to its full name including the team in parentheses, and APPLE_TEAM_ID
   to the ten-character team. Use a locally configured notarytool Keychain
   profile referenced by FS_NOTARY_PROFILE. Keep credentials out of Git.
3. Build with the command above. The wrapper signs the staged runtime
   before the build pins its digest. Tauri signs the app. Inspect the
   resulting package again. Any nested resource change requires a rebuild.
4. On the approved candidate only, `python3 -IB scripts/mac_package.py notarize "$DMG"`
   signs the disk image **in place**, submits it to Apple, waits for an
   accepted result, staples the DMG and verifies it. This command performs
   preflight before submission and defers Gatekeeper until stapling.
   The submission result stays in target/release-notices/notary-result.json.
5. Repeat `python3 -IB scripts/mac_package.py verify "$DMG"` against the
   stapled artifact. Save the final SHA-256. Validate Keychain access
   and app identity on the installed copy. Do not distribute on any failure.

## Clean Mac acceptance record

Use a separate standard account without a development checkout, staged
models, test permissions or existing data. Record the exact previous and
candidate versions, hashes, team, macOS, hardware, camera, pass or fail
and any defects for each row. Use consented disposable test data only.

| Test | Required observations |
|---|---|
| Fresh install | Transfer the stapled image with quarantine preserved. Disconnect networking. Open via Finder, copy to Applications, eject and launch. Verify normal Gatekeeper behavior, startup off and no capture before consent. Check model loading in Diagnostics during an opt-in dry run. |
| Upgrade | Install the previous signed build, enroll, select apps and enable launch at sign-in. Replace it with the candidate. Follow ADR 0017 for denied and interrupted migration, reboot, pending login approval, Keychain readback and remembered mode. Verify offline loading again. |
| Rollback | Use a disposable account and the previous signed package. Stop protection and disable login first. Confirm a compatible earlier build reads its data or offers a visible recovery path. Do not assume a legacy build can read migrated templates. Restore the newer app to remove protected data if needed. |
| Uninstall | Follow the privacy guide. Verify that startup no longer occurs on reboot, no enrollment or shield approval survives explicit deletion, settings and exports are removed, and reinstall starts without consent. Check canceled deletion separately. |

Real locking, Keychain changes, reboot, login changes and deletion require
an explicitly authorized session. Record native outcomes separately from
synthetic test results. Keep this checklist open until all rows pass.
