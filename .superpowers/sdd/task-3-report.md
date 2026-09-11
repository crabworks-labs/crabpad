# Task 3 Report

## Status

Completed Task 3 host draft meeting flows and index synchronization.

## Implementation

- Added strict bridge parsing and host dispatch for `meetingCreateDraft`, `meetingStartDraft`, and `meetingUpdateParticipants`, including empty-title, identifier, participant shape/count, and field-length validation.
- Added `meetingCreateResult` and mirrored the new protocol types in the frontend bridge definition without implementing Task 5 UI.
- Draft creation now exclusively allocates and persists a `draft` meeting, synchronizes SQLite, and does not start timing, recording, capture, or ASR.
- Draft start validates the opened meeting ID and phase, persists `recording`, synchronizes SQLite, emits state change, and only then enters the existing recording/ASR path.
- Participant updates persist complete four-field profiles and replace SQLite participant rows transactionally.
- List/open/status now return complete participant, creation-time, and sorted recording metadata; list refresh rebuild failures remain non-blocking.
- SQLite schema advanced to v2 with safe v1 migration for `created_at` and participant profile/ordinal columns; added incremental upsert and path update operations.
- Rename now writes `meeting.json` and index path against the new directory.
- Archive now includes drafts, persists/indexes cancellation, synchronizes an opened global session, stops active pipelines, and emits state change.

## TDD Evidence

Initial focused bridge test run failed at compile time because the three new variants and create-result function were absent. Initial focused database test run failed because `sync_session` and `update_session_path` were absent. Implementations were added only after those failures.

## Verification

- `cargo test --bin crabpad --offline bridge::tests:: -- --nocapture`: 38 passed, 0 failed.
- `cargo test --bin crabpad --offline db::tests:: -- --nocapture`: 14 passed, 0 failed.
- `cargo test --bin crabpad --offline tests::meeting_ -- --nocapture`: 2 passed, 0 failed.
- `node --test D:/cache/code_agent/workspace/te/.worktrees/meeting-history-sqlite/ui/tests/meeting-m3.test.mjs`: 11 passed, 0 failed.
- `npm --prefix D:/cache/code_agent/workspace/te/.worktrees/meeting-history-sqlite/ui run build`: passed (`vue-tsc --noEmit` and Vite build).
- `cargo check --bin crabpad --offline`: passed with no Rust compiler warnings; build script notes the expected ignored `ui/dist` fallback at Cargo invocation time.
- `cargo test --bin crabpad --offline`: 228 passed, 0 failed; one pre-existing `unused_doc_comments` test-build warning in `src/host.rs`.
- `git diff --check`: passed; Git emitted only the existing LF-to-CRLF checkout notice for `src/db.rs`.

## Commit

- `4ad0faa301258f9adcbf1365ca8d67459d5de975` — `feat: wire draft meeting host flows`

## Final Follow-up

- `5c4f3b0bea7ccf96f974a101b0df4ca11cdddf31` — `fix: include drafts in bounded archive lookup`
- The final `src/main.rs` adjustment reuses the bounded `find_recoverable` scan for active meetings, then performs a draft-only fallback so drafts remain archivable while the normal binary no longer reports `find_recoverable` as dead code.
- `cargo test --bin crabpad meeting::tests::find_recoverable_filters_active_and_sorts_latest_first --offline`: 1 passed, 0 failed; the test target emitted the pre-existing `unused_doc_comments` warning in `src/host.rs` and the expected build-script `ui/dist` fallback notice.
- `cargo test --bin crabpad tests::meeting_ --offline`: 2 passed, 0 failed; the same pre-existing test-target warning and build-script fallback notice were emitted.
- `cargo check --bin crabpad --offline`: passed (`Finished dev profile`); no Rust compiler warnings, only the expected build-script `ui/dist` fallback notice.

## Review Rework (2026-09-11)

- PCM chunk accounting and ASR finalization now persist `meeting.json` first, publish the cloned in-memory snapshot second, then synchronize SQLite outside `MEETING`; SQLite failure remains diagnostic-only.
- SQLite schema v3 indexes `chunks_done`, `chunks_total`, and `chunk_seq`; the sync test verifies both chunk counters and transcript rows.
- Archive now uses an exact unbounded `meetingId` filesystem lookup. A pure disposition helper distinguishes the current pipeline owner from detached crash residue; current archive stops capture/ASR before cancellation and updates global state, while ended meetings are rejected.
- Draft start uses a pure identity/phase validation helper, persists before committing memory, and reports recording-start degradation through both `meetingEvent(kind=error)` and the successful start result error field.
- Participant updates likewise clone under `MEETING`, persist outside it, then commit and index. PCM/ASR mutations are serialized by a dedicated persistence mutex without holding `MEETING` across filesystem or SQLite I/O.
- Added helper tests for exact lookup beyond 16 sessions, draft no-audio/start validation, current versus detached archive semantics, and SQLite transcript/count synchronization. Existing rename/index test continues to assert the new directory path and archive state.

### Rework Verification

- `cargo test --bin crabpad --offline`: 231 passed, 0 failed (one pre-existing `unused_doc_comments` test warning in `src/host.rs`).
- `node --test ui/tests/meeting-m3.test.mjs`: 11 passed, 0 failed.
- `cargo check --bin crabpad --offline`: passed with no Rust compiler warnings; expected build-script fallback notice because `ui/dist/index.html` is absent.
- `git diff --check`: passed.
