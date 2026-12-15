# macOS evaluation and upgrade check

Run `python3 -I scripts/mac_evaluation.py init` from the repository. This
creates `~/Library/Application Support/FaceSentinel-Evaluation` with
owner-only directories. Keep inputs there, outside git. The directory
permissions do not encrypt files or exclude backups, administrators or
programs running as the same user. Use an isolated, encrypted Mac account
and follow the agreed consent, retention and deletion plan. Do not send
face samples, trial files, credentials or Keychain contents through chat.

## Before scoring

1. Use the verified macOS runtime and INT8 model staged by the normal
   DMG build in `target/bundle-models`. Keep the
   [FP32 reference](https://media.githubusercontent.com/media/opencv/opencv_zoo/48b10fa505aeb51fbd127fc60a5c660040e823b7/models/face_recognition_sface/face_recognition_sface_2021dec.onnx)
   in `target/model-cache/sface-fp32.onnx`. The offline loader checks its
   length and SHA-256 before inference. The app does not bundle it.
2. In the private workspace use `profiles/candidate.json` following
   [the profile schema](../src-tauri/macos-development.json), with
   evaluation_sha256 null. Use `profiles/liveness-bands.txt` for the
   two cutoffs. Preserve its exact bytes when computing bands_sha256.
3. Prepare `profiles/protocol.json` with a numeric fp32_accept, a camera
   description including resolution, and limitations. Set consent_verified
   and subjects_separated to true only after checking both for recognition
   and PAD, including impostors. Neither flag establishes consent. Use one
   camera configuration per report and avoid serial numbers or names.
4. Place consented, separately aligned 112×112 RGB8 crops in `crops`.
   Each filename is a unique lowercase hex token of 1–64 characters plus
   `.rgb`. Use the live alignment procedure. Never use enrollment crops
   as probes. The evaluator rejects exact pixel reuse across subjects or
   gallery/probe roles. Check near duplicates and subject labels manually.
5. Use `trials/calibration.txt` and `trials/heldout.txt`. Each line follows
   the [paired protocol](adr/0017-macos-calibration.md), replacing the two
   score columns with 5–10 comma-separated enrollment crop tokens and one
   probe crop token or unavailable. Keep tokens stable across trials.
   Both models run on identical input. No scores or identifiers are saved.
   Record upstream detection or quality failures as unavailable. The
   aligned evaluator alone cannot validate those upstream stages.
6. Use `trials/calibration-pad.txt` and `trials/heldout-pad.txt` for
   [presentation scores](phase5.md) with kind, lighting, pose and score
   or unavailable on every row. Keep the subject ledger separate. PAD
   rows lack identifiers, so the script cannot check their split.

## Run and review

Run `python3 -I scripts/mac_evaluation.py calibration` while selecting
settings. It does not read held-out files. Freeze thresholds, camera,
quality gates, model versions, bands, a new revision and acceptance criteria
before running `python3 -I scripts/mac_evaluation.py heldout`. Do not tune
against the held-out set. Use fresh held-out subjects after changes.

Reports in `reports` contain aggregate metrics and candidate settings.
The filename includes the SHA-256 of the exact JSON bytes. Review sample
sizes, errors, nonresponses, supported cameras and limitations before
publishing claims. If approved, copy the frozen candidate to a separate
reviewed profile and set only evaluation_sha256 to the held-out digest.
Follow [the distribution build instructions](adr/0017-macos-calibration.md).
Build checks cover profile equality, report digest and required aggregate
groups. They cannot verify provenance, statistical sufficiency or approval.

## Signed migration

Mount the intended upgrade DMG and run the following command using the
expected Apple Team ID from the signing account. Keep the staged models
from the same build.

```sh
python3 -I scripts/mac_evaluation.py check-upgrade \
  --app /Volumes/FaceSentinel/FaceSentinel.app --team "$APPLE_TEAM_ID"
```

This checks signature integrity, Developer ID, team, identifier and asset
bytes without launching the app. On success follow the interactive upgrade
matrix in ADR 0017. Record authorization denial, migration readback, login
approval, reboot and restoration separately. No interactive pass is
inferred from signature checks.

For a synthetic smoke test with both models staged, run
`FS_TEST_PAIRED=1 python3 -IB -m unittest discover -s scripts -p 'test_mac*.py'`.
