# 0004  Separate policy decisions from session confirmation

Accepted for Phase 3 development. The desktop remains disabled. The pure
policy begins in Starting only when explicitly constructed by backend code.
The monitor worker owns the policy, a locker and lifecycle callbacks. Feed
each observation from one tracked face in one frame. The worker accepts
no pixels into its queue and keeps no previous match for reuse. Track
association remains the inference producer's responsibility.

Use the same Instant for the worker clock and each spawn_capture_at call.
The earliest active deadline wakes the dispatcher without waiting for a
frame. A missing complete observation is a combined capture and inference
watchdog failure. Explicit device and model errors identify the failing
worker. A delayed or reordered sample fails closed. An on-time owner
match must include live evidence. Startup and first failure deadlines
cannot be extended by changing failure reasons.

Strict and balanced absence windows are 500 and 1500 ms. Other timings
and retry counts are explicit caller inputs. These windows describe the
decision from the first failed sample under healthy scheduling. They do
not guarantee sensor or OS timing. Both profiles require live evidence
in this prototype. With no shield available, the diagnostic policy uses
a confirmed additional face as a lock trigger. No release defaults are set.

The [Windows lock call](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-lockworkstation)
is asynchronous. Keep capture running until the current session reports
a lock through [WTS registration](https://learn.microsoft.com/en-us/windows/win32/api/wtsapi32/nf-wtsapi32-wtsregistersessionnotification).
Only that notification produces StopCapture. A late lock confirmation can
resolve Fault. Otherwise the critical callback reports exhausted retries.
On unlock, resume or timed pause expiry, restart capture and require new
evidence. The worker submits pauses only after operation-specific Windows
verification. The pure policy event API is internal backend logic and must
never be exposed as IPC.

The development worker retains 128 timestamped status changes in memory.
Only reason codes, deadlines, attempts and state are retained. Phase 4 must
surface critical faults and pause countdowns and handle durable event
retention. Lifecycle callbacks must be nonblocking. Keep the worker owned
by the backend for the whole monitoring lifetime. Dropping every handle
ends this prototype. An independent process supervisor is out of scope.
