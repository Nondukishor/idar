# 0010 — Live pipeline on macOS with a dry-run lock

The owner asked to wire the live pipeline into the app. macOS is the only
platform with in-app enrollment, so protection can be turned on there
only. Three security choices were made by the owner on 2026-12-16:

1. **Dry-run lock.** macOS has no documented public API that locks the
   session immediately, and the plan forbids undocumented mechanisms. The
   pipeline runs for real (camera, YuNet, SFace, policy, watchdog). A lock
   request records a `dryRunLock` event and is confirmed to the policy as
   a session lock, so capture stops exactly as it would after a real lock.
   The user resumes from the dashboard, which stands in for an unlock.
   Candidates for a real lock (Ctrl+Cmd+Q through CGEvent with
   Accessibility permission, or display sleep with an immediate password
   requirement) are deferred.
2. **Liveness.** Arming loads MiniFASNet when both
   `minifasnet_v2_2.7_80x80.onnx` and `liveness-bands.txt` (`SPOOF_MAX
   LIVE_MIN`, as validated with `pad_report`) are in the models folder.
   The app ships no default bands, and one file without the other refuses
   to arm. Without both, `policy::Settings::allow_unavailable_liveness`
   accepts "unavailable" as passing. A confirmed spoof still locks, evidence from
   another frame or track is still discarded, and `Policy::start` refuses
   the flag when `debug_assertions` is off, so a release build cannot
   arm without a liveness model. `arm` checks this before the
   Accessibility or camera prompt. The dashboard and Diagnostics say so.
3. **Development threshold.** `matching::DEV_ACCEPT` is 0.363, OpenCV's
   published SFace cosine threshold. The best score over the enrolled
   samples is used. Below `DEV_REJECT` (0.25), a good-quality face is a
   confident stranger and locks immediately; between the two it is
   ambiguous and only runs the absence timer. Neither value is calibrated
   for the INT8 model, this camera or any population.

## Structure

`fs_monitor::pipeline` holds the platform-independent loop: an `Engine`
(detector, recognizer, optional liveness, matcher, IoU track keeper) and
`run`, which follows the adaptive cadence, beats the watchdog heartbeats
and sends observations to the worker. The largest face is the owner
candidate; every other detection is an additional face. A face that does
not overlap the previous one starts a new track, so trust does not carry
over. Pixels never leave the inference thread.

`src-tauri/src/monitor.rs` owns the macOS controller. The policy thread
only enqueues lifecycle commands (restart, stop, fault, dry-run lock) to
the controller, which starts and joins the capture and inference threads.
The watchdog (3 s) re-arms on each capture restart. Turning protection
off and quitting while it is on both need fresh Touch ID or password
verification, including Cmd+Q from the app menu. Enrollment, deleting
the enrollment and changing the profile are blocked while it is on.

## Not done

- No real lock, so the 500 ms Strict target is measured only to the lock
  *request*.
- macOS session lock, unlock, sleep and wake notifications are not
  observed. Sleep shows up as a camera failure and a dry-run lock.
- The armed state is not persisted. Protection is off after relaunch.
- Windows has no in-app enrollment, so it cannot be armed yet. Its real
  `WindowsLocker` is not used by the pipeline.
