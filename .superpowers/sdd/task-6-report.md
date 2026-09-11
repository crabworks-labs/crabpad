# Task 6 Report

## Status

Implemented the frontend meeting search interface (lexical with explicit semantic/hybrid degradation) and the settings migration-result presentation. Rust untouched: the host search command (`meetingSearch`) is not implemented yet, so per the brief only the frontend interface and the lexical fallback placeholder were built.

## Changes

- `ui/src/bridge/protocol.ts`: added `meetingSearch{query,mode,project?,limit?}` (mode = `'lexical'|'semantic'|'hybrid'`) and the unified reply `meetingSearchResult{query,mode,items,degraded,error?}` with items carrying `meetingId/project/title/kind/snippet/createdAt/t0/t1/dir` (t0/t1 nullable); added `isMeetingSearchMode` and a strict `parseHostMessage` case mirroring the repo's whitelist style.
- `ui/src/bridge/client.ts`: `sendMeetingSearch(query, mode='lexical', project?, limit?)` — omitted optional fields when empty (request shape covered by tests).
- `ui/src/meeting/store.ts`:
  - `searchMeetings(query, mode='lexical', project?, limit?)` — lexical sends the bridge command and arms a `SEARCH_FALLBACK_MS` (400ms) timer; since the current host whitelist silently ignores unknown `t`, the timeout always degrades to the local scan (`degraded=true` + i18n reason). semantic/hybrid do not send anything and never fake vector results: they immediately run the lexical local scan with `degraded=true` and an explicit "capability not enabled" error, and the executed mode stays `'lexical'`.
  - `searchMeetingHistory(items, query, project?, limit?)` pure fallback (exported, tested): case-insensitive substring match over title/project of the already host-provided history list, newest-first, project filter, limit (default `SEARCH_DEFAULT_LIMIT=50`), producing `kind='meeting'` metadata hits with `t0/t1=null` (no fabricated transcript hits).
  - `handleSearchResult` reconciles by query echo (stale replies dropped) and cancels the fallback timer; `clearSearch`/`reset` clear the module-level timer.
- `ui/src/App.vue`: routes `meetingSearchResult` into the meeting store.
- `ui/src/components/MeetingHome.vue`: optional search entry (input + Search/Clear buttons, Enter triggers); active search shows a results block above the project groups with kind badge (i18n `meeting.searchKind.*`, raw-kind fallback), title, optional `t0–t1` via `formatMMSS`, snippet, created time and per-item open action; busy/no-result/degraded notes included.
- `ui/src/components/SettingsDialog.vue` (storage section, consumes existing `meetingStorageMigrateResult` store state): under the meeting storage folder row it now shows the source-folder count of the latest migration report, busy text, per-source rows with path plus status (`st.migSourceOk` when deleted, `st.migSourceKept` when copied-but-retained) or the failure reason in error color, and a Retry button gated on `storageMigrationRetryable` and not busy. Saving with a changed meeting folder keeps the dialog open showing "waiting for migration result" and auto-closes when the host-triggered migration reply updates the store; during that wait Cancel closes without snapshot rollback (the save already took effect), so an unresponsive host can never trap the user.
- `ui/src/i18n.ts`: zh/en strings for search and migration presentation; `ui/src/styles.css`: `.mig-title/.mig-path/.mig-fail`.

## TDD Evidence

- RED: `node --experimental-strip-types --test tests/meeting-m3.test.mjs` — the 5 new Task 6 tests failed (`searchMeetings is not a function`, missing protocol/client members).
- GREEN: after implementation all pass; one test expectation was corrected during the cycle ('ALPHA' legitimately matches projects 'Alpha' and 'alpha' under case-insensitive matching).

## Verification

- `node --experimental-strip-types --test tests/*.test.mjs` — 21 passed, 0 failed.
- `npm run build` — `vue-tsc --noEmit` and Vite production build passed.
- `git diff --check` — passed.
- Rust untouched; cargo checks not required by the brief.

## Commit

- Single commit containing the code changes and this report: `feat: expose meeting search and migration results` (see `git log -1` for the final hash).
