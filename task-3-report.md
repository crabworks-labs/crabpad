# Task 3 Review Fixes

## Changes

- Added meeting pipeline lifecycle ownership with per-generation cancellation tokens and join handles for capture pipelines and ASR workers.
- Current-meeting archive now stops capture, cancels and joins only that meeting's pipeline generations, reloads the latest file-backed session, and persists `cancelled` under the same serialization boundary used by chunk/transcript commits.
- Pipeline commits validate both cancellation generation and meeting identity before writing files, mutating memory, synchronizing SQLite, or emitting events.
- Transcript manual correction now releases the `MEETING` lock during file I/O, publishes memory only after authoritative file persistence, then synchronizes SQLite diagnostically.
- Strengthened SQLite regression coverage for all chunk counters and all transcript fields, including replacement after manual correction.
- Added regressions for archive/worker serialization, detached-generation isolation, and record-on dual-channel error reporting.

## Verification

- `cargo test --bin crabpad --offline`: 234 passed, 0 failed.
- `node ui/tests/meeting-m3.test.mjs`: 11 passed, 0 failed.
- `cargo check --bin crabpad --offline`: passed.
- `git diff --check`: passed.

Existing non-blocking warnings remain: missing local `ui/dist/index.html` causes the documented P0 asset fallback during Rust builds, and `src/host.rs` has a pre-existing unused doc-comment warning in test compilation.

## Final Review Closeout (2026-09-11)

- `MeetingPipeline` now explicitly owns a closeable capture-to-ASR sender. Capture `Ended`, `DeviceLost`, unexpected capture-channel disconnect, and recovery ASR-only enqueue all close the channel explicitly rather than relying on incidental sender drop order.
- Current-session archive removes pipeline ownership, cancels every matching generation before entering the shared persistence boundary, commits `cancelled` to `meeting.json`, memory, and the SQLite index under that boundary, and emits only the cancelled state event. Workers blocked at `write_chunk`, `finalize_chunk`, device-loss handling, or stopping-to-done completion re-check cancellation after acquiring the boundary and cannot persist or emit afterward.
- Archive no longer joins capture/ASR on the UI message thread. Capture stop and all joins move to a named reaper thread; an ASR HTTP request/retry may finish asynchronously but its cancelled token prevents all subsequent meeting writes and events.
- Added injected lifecycle regressions for persistence-boundary contention and explicit sender closure across normal capture end, device loss, abnormal capture disconnect, and recovery ASR-only operation. The archive contention test asserts file/SQLite/memory projections remain `cancelled` and that no `chunkDone` or `transcript` follows cancellation.
- `chunk_seq` remains a host-internal audio filename continuation counter. It is intentionally not added to meeting open/list/status responses; no bridge protocol expansion was made.
- Task 4 and Task 5 were not changed.

Final verification: `cargo test --bin crabpad --offline` passed 235/235; `node ui/tests/meeting-m3.test.mjs` passed 11/11; `cargo check --bin crabpad --offline` passed; `git diff --check` passed. The documented missing-`ui/dist` fallback warning and pre-existing test-only `src/host.rs` doc-comment warning remain unchanged.
