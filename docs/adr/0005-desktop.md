# 0005  Keep the development dashboard separate from armed mode

The main local webview receives an explicit allowlist of application commands.
No general filesystem, shell, camera, startup plugin or remote IPC access
is granted to the frontend. The Rust backend owns the versioned snapshot.
A same-directory temporary file is synced before replacement. Opening an
unreadable or unsupported store reports an error and preserves the file.
The snapshot contains no armed flag, raw frames, embeddings or credentials.

The activation gate remains closed. Consent is a preference, separate from
OS authorization. A Windows prompt begins on the window thread and resolves
asynchronously for the requested operation. The test prompt grants no
authority for later commands. Every profile, startup, retention or history
deletion request needs a new verification. Unsupported hosts reject them.
Read-only diagnostics and local activity export remain available.

The balanced profile is the initial simulation choice. The demo feeds
synthetic owner and absence observations to the Phase 3 policy and confirms
a single mock request. Its result cannot arm monitoring. The separate
Windows manual action reports submission only. Automatic monitoring,
authenticated pause and armed quit are deliberately unreachable while
the prerequisite recovery and Windows hardware checks remain open.
