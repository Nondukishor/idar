# 0001  Keep the shell inert during Phase 0

Accepted for the development scaffold.

The Tauri binary has no commands, capabilities, plugins or monitoring workers.
React describes the disabled build. Future runtime status must come from Rust.
The six libraries define contracts independently of Tauri. Tests inject
synthetic frames and simulated failures without OS side effects. Mock stores
and lockers are for tests only and must never be wired to armed mode.

# Model provenance

An empty manifest explicitly records that no artifact has been verified.
Schema validation only checks metadata structure. Before adding a model,
verify rights, revision, byte count, digest and actual tensor contracts.
Implement package and load checks before accepting assets. No runtime fetch.
