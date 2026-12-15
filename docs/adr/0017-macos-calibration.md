# 0017 — Mac profiles, evaluation and migration

## Recognition and quality

The application and offline evaluator now use the maximum cosine across
the same set of 5–10 templates. A malformed template invalidates the
comparison. Recompute any earlier minimum-cosine results before comparing
versions. A change in the number of enrolled samples can change the error
rates. Keep the number and sampling procedure fixed across comparisons.

The [development profile](../../src-tauri/macos-development.json) preserves
the existing experimental values. Its schema includes detector, quality,
enrollment agreement and recognition limits, a revision and SHA-256 pins for
the exact manifest and bands files. The Mac build script validates and embeds
the profile. Diagnostics shows its revision. Release binaries look only in
bundled resources. The build checks each staged model and records the staged
runtime digest. The app verifies the runtime before loading it and checks
the model bytes and liveness bands at use. If distribution signing changes
the nested dylib, stage its final signed bytes before calculating the digest
and verify the installed bundle. That workflow remains untested.

## Offline evaluation

The [Mac evaluation workflow](../mac-evaluation.md) includes an opt-in
aligned-crop evaluator and private report generation. The precomputed
score interface below remains available for independent comparisons.

Use consented, pseudonymized trials outside the repository. Separate
calibration and held-out subjects, including every enrolled owner and
impostor. Select the candidate thresholds and quality settings on calibration
data only. Freeze them before examining held-out results. Use the same
aligned samples, preprocessing and trial order for INT8 and FP32. Generate
both sets of per-template cosine scores independently. The default reporter consumes
scores. Only the optional offline Mac feature runs FP32 inference.

Each whitespace-separated input row contains eight fields in this order.

| Field | Values |
| --- | --- |
| Split | calibration or heldout |
| Enrolled owner | Opaque subject token |
| Probe subject | Same token for a genuine trial, different for an impostor |
| Trial | genuine or impostor |
| Lighting | normal, bright, dim or backlit |
| Pose | front, left, right, up or down |
| INT8 scores | 5–10 comma-separated cosines or unavailable |
| FP32 scores | Same number of cosines or unavailable |

Both splits must have both classes. The reporter rejects overlapping subjects
and reports aggregate counts and rates per split, lighting and pose. No
subject tokens or per-trial scores are emitted. Missing decisions are
reported separately. Operational FRR counts a nonresponse as rejection.
Operational FAR counts no acceptance for an unavailable score.

```sh
cargo run --locked -q -p fs-security --bin recognition_report -- "$INT8_ACCEPT" "$FP32_ACCEPT" < "$PAIRED_TRIALS"
cargo run --locked -q -p fs-security --bin pad_report -- "$SPOOF_MAX" "$LIVE_MIN" < "$HELDOUT_PAD"
```

The [PAD report](../phase5.md) accepts an optional pose between lighting
and score. Use a separately held-out trial file. Record camera model,
resolution, OS, model hashes, trial counts and nonresponses. AVFoundation
discovers built-in and external cameras. No camera has a measured production
accuracy claim yet. Validate each proposed camera and lighting condition.

## Distribution inputs

The usual DMG command creates a local development build. For a distribution
candidate, use an independently reviewed profile with a new revision,
`evaluation_sha256` matching the aggregate evaluation report, and the
manifest and bands digests matching the candidate. Keep reports outside
the repository. The hash binds the reviewed file to the build. It cannot
verify the quality of the experiments, licensing, signing or release approval.

```sh
FS_MAC_DISTRIBUTION=1 FS_MAC_PROFILE="$PROFILE_PATH" \
FS_MAC_EVALUATION="$REPORT_PATH" FS_LIVENESS_BANDS="$BANDS_PATH" \
pnpm run tauri build -- --bundles dmg
```

## Keychain and login items

Development builds retain the login Keychain. Distribution mode uses the
[data protection Keychain](https://developer.apple.com/documentation/security/ksecusedataprotectionkeychain)
with device-only access while unlocked and synchronization disabled.
Use a signed test app with the intended Keychain access group. When starting
protection, migration asks for fresh OS verification, decodes the old record,
copies the original bytes to a separate service, reads them back, and only
then removes the original. Conflicts block migration. Identical interrupted
copies can resume. A denied prompt leaves the old item in place. Reapprove
shield selections in Settings for the new Keychain.

On macOS 13 and later the app uses [SMAppService.mainApp](https://developer.apple.com/documentation/servicemanagement/smappservice/mainapp).
An old LaunchAgent remains active until the owner selects **Verify and
migrate login item** and macOS confirms registration. If approval is
pending, check Login Items in System Settings and finish migration in
FaceSentinel. The main app service can open the dashboard at login.
Remembered protection and its dry-run preference stay in local settings.
The tray and session observer are initialized before restoring protection.

Native acceptance still requires a signed upgrade on an isolated Mac account.
Exercise denied prompts, locked or missing Keychain, duplicate records,
registered and pending login items, a reboot, and migration of both dry-run
and real protection. Confirm a visible failure and retry path on errors.
