# Task 2 Report

- Fixed exclusive session directory allocation in `src/meeting.rs` and wired `flow_meeting_start` in `src/main.rs`; suffix IDs now match final directory names and cannot race via exists-only checks.
- Completed list/open bridge shapes in `src/bridge.rs` and `ui/src/bridge/protocol.ts`: draft/createdAt, participant profiles, and recording metadata (empty when absent). Legacy list/open fields default safely.
- Participant profiles now remain typed objects in `ui/src/meeting/store.ts`; start/summarize explicitly map profiles to names, and open restores full profiles. Meeting chips render names.
- Added/updated Rust shape and exclusive-allocation coverage. Draft state machine remains non-recording and rejects invalid transitions; no production recording pipeline is entered by draft state.
- Commits: `b91ba1ef4f4d322344b0112ca00e70fae5a46ec5`, `432841974300543bcaa28155d0a6406029173b1d`.
- Tests: `cargo test --bin crabpad --offline` — 217 passed, 0 failed. `cargo check --bin crabpad --offline` passed (existing warnings: unused doc comment and dead-code helper warnings).
- Frontend Node test is blocked: `node --test ui/tests/meeting-m3.test.mjs` cannot resolve `pinia` (`ERR_MODULE_NOT_FOUND`). No package was installed, per constraint. `npx tsc` is likewise unavailable because TypeScript is not installed locally and npm install was prohibited.
- Task 3 createDraft/new UI functionality was not implemented.

## Review rework (2026-09-11)

- Added persisted `createdAt`/`created_at` independent from `startedUnix`; starting a draft now preserves its creation timestamp. Legacy `meeting.json` files fall back to `startedUnix`, and list/open return the stored creation time.
- Removed the exists-only `unique_session_dir`; production uses only exclusive `allocate_session_dir`. Added stable multi-collision, no-overwrite, and concurrent allocation tests.
- Added explicit Draft rejection tests for Pause/Resume/Stop/Cancel and a production-used `can_start_recording_pipeline` helper proving only Recording can start WASAPI/ASR.
- Kept participant profiles in the store and legacy name projections unchanged. Confirmed recordings as `string[]`; frontend parsing rejects object entries and defaults missing legacy fields.
- Verification: `cargo test --bin crabpad --offline` — 220 passed, 0 failed; `cargo check --bin crabpad --offline` passed with the existing dead-code warning for Task 3 draft methods. Node protocol test remained blocked exactly by `ERR_MODULE_NOT_FOUND: Cannot find package 'pinia'`; no package installation was attempted.

## Final narrow rework (2026-09-11)

- Fixed both meeting participant chip removal handlers to pass `participant.name`, matching the store action's string signature and restoring runtime deletion.
- Updated the M3 participant assertion to the typed `Participant[]` shape and added a remove-then-restore regression assertion without changing summary expectations.
- Verification: `cargo check --bin crabpad --offline` passed (existing Task 3 dead-code warning; `ui/dist` fallback warning). `cargo test --bin crabpad --offline` passed — 220 passed, 0 failed (existing unused doc-comment warning; `ui/dist` fallback warning). `node --test ui/tests/meeting-m3.test.mjs` remained blocked by `ERR_MODULE_NOT_FOUND: Cannot find package 'pinia'`; no package installation was attempted.
