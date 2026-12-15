# 0003  Separate enrollment candidates from persistent records

Accepted for Phase 2 development. A single process-wide ONNX Runtime environment
owns independent CPU model sessions. Both models are verified against the
compiled manifest. The desktop shell does not load either model.

The Windows backend uses the [desktop consent interop API](https://learn.microsoft.com/en-us/windows/win32/api/userconsentverifierinterop/nf-userconsentverifierinterop-iuserconsentverifierinterop-requestverificationforwindowasync).
Begin, save or replace, and delete each prompt separately. Only Verified
allows the requested operation. A candidate borrows its vault and commit
consumes it. Dropping the candidate cancels enrollment. The mock store has
no access to Windows persistence.

Use [per-user DPAPI](https://learn.microsoft.com/en-us/windows/win32/api/dpapi/nf-dpapi-cryptprotectdata)
without machine scope. The record contains a schema revision, model version,
creation timestamp, count and five to ten normalized vectors. A same-directory
temporary file receives an owner-only protected DACL and is flushed before
replacement. Serialized plaintext and owned embeddings are zeroized on drop.
Runtime buffers and compiler-generated copies may remain in memory.
Same-user malware and rollback defenses are outside this prototype.
