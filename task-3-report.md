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
