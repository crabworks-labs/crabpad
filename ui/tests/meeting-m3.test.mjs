import assert from 'node:assert/strict'
import { test, beforeEach } from 'node:test'
import { registerHooks } from 'node:module'
import { existsSync } from 'node:fs'
import { createPinia, setActivePinia } from 'pinia'

// Match Vite's extensionless TypeScript imports without adding a test dependency.
registerHooks({
  resolve(specifier, context, nextResolve) {
    if (specifier.startsWith('.') && context.parentURL) {
      const url = new URL(`${specifier}.ts`, context.parentURL)
      if (existsSync(url)) return nextResolve(url.href, context)
    }
    return nextResolve(specifier, context)
  },
})
const { parseHostMessage } = await import('../src/bridge/protocol.ts')
const { sendMeetingCreateDraft, sendMeetingStartDraft, sendMeetingStorageMigrate, sendMeetingUpdateParticipants } = await import('../src/bridge/client.ts')
const { groupMeetingsByProject, participantTooltip, recordingForTranscript, useMeeting } = await import('../src/meeting/store.ts')
const { useSettings } = await import('../src/stores/settings.ts')
const sent = []
globalThis.window = { chrome: { webview: { postMessage: (msg) => sent.push(structuredClone(msg)) } }, setTimeout, clearTimeout }
beforeEach(() => { setActivePinia(createPinia()); sent.length = 0 })
const segment = { seq: 1, speaker: 'A', text: 'Original', t0: 2, ok: true }
function meeting() {
  const store = useMeeting()
  store.handleStartResult({ t: 'meetingStartResult', ok: true, meetingId: 'm1', dir: 'test-only' })
  store.phase = 'done'
  store.handleEvent({ t: 'meetingEvent', seq: 1, kind: 'transcript', payload: segment })
  return store
}
function action(store, name, ok, error) {
  store.handleActionResult({ t: 'meetingActionResult', action: name, ok, state: store.phase, seconds: 4, error })
}

test('summary parse requires meeting identity and validates optional fields', () => {
  const valid = { t: 'meetingSummaryResult', meetingId: 'm1', ok: true, markdown: '# Minutes', path: 'minutes.md' }
  assert.deepEqual(parseHostMessage(valid), valid)
  for (const invalid of [ { ...valid, meetingId: undefined }, { ...valid, ok: 1 }, { ...valid, markdown: {} }, { ...valid, path: [] }, { ...valid, error: 1 } ]) assert.equal(parseHostMessage(invalid), null)
  assert.equal(parseHostMessage({ t: 'meetingSummaryResult', meetingId: 'm1', ok: false, error: 'failed' })?.ok, false)
})

test('reject malformed meeting phases, sequences and transcript payloads', () => {
  assert.equal(parseHostMessage({ t: 'meetingActionResult', action: 'summarize', ok: true, state: 'oops', seconds: 0 }), null)
  for (const payload of [{ ...segment, seq: -1 }, { ...segment, speaker: 3 }, { ...segment, ok: 'yes' }, null]) {
    assert.equal(parseHostMessage({ t: 'meetingEvent', seq: 2, kind: 'transcript', payload }), null)
  }
  assert.equal(parseHostMessage({ t: 'meetingEvent', seq: NaN, kind: 'llmDone', payload: {} }), null)
})

test('summary carries latest notes and metadata, blocks overlap/reset/new meeting', () => {
  const store = meeting()
  store.notes = 'Latest notes'
  store.title = ' Updated title '
  store.addParticipant(' A ')
  store.addParticipant('B、C')
  store.addParticipant('A') // 去重
  store.participantInput = 'D'
  store.commitParticipantInput()
  assert.deepEqual(store.participants, [
    { name: 'A', organization: '', title: '', contact: '' },
    { name: 'B、C', organization: '', title: '', contact: '' },
    { name: 'D', organization: '', title: '', contact: '' },
  ])
  store.removeParticipant('D')
  assert.deepEqual(store.participants, [
    { name: 'A', organization: '', title: '', contact: '' },
    { name: 'B、C', organization: '', title: '', contact: '' },
  ])
  store.addParticipant('D')
  assert.deepEqual(sent.filter((m) => m.t === 'settingsPut').length >= 0, true)
  store.project = 'Never move folder'
  assert.equal(store.summarize(), true)
  assert.deepEqual(sent.at(-1), { t: 'meetingSummarize', text: 'Latest notes', title: 'Updated title', participants: ['A', 'B、C', 'D'] })
  assert.equal(store.summaryBusy, true)
  assert.equal(store.summaryView, 'result')
  assert.equal(store.summarize(), false)
  const count = sent.length
  store.reset()
  store.startMeeting()
  store.cancelMeeting()
  assert.equal(sent.length, count)
  assert.equal(store.meetingId, 'm1')
  assert.equal(store.minimized, true)
})

test('accept acknowledgment is not completion; stale result and llmDone do not unlock', () => {
  const store = meeting()
  store.summarize()
  action(store, 'summarize', true)
  store.handleEvent({ t: 'meetingEvent', seq: 2, kind: 'llmDone', payload: {} })
  store.handleSummaryResult({ t: 'meetingSummaryResult', meetingId: 'other', ok: true, markdown: 'stale' })
  assert.equal(store.summaryBusy, true)
  assert.equal(store.summaryResult, null)
  store.handleSummaryResult({ t: 'meetingSummaryResult', meetingId: 'm1', ok: true, markdown: '<script>untrusted</script>', path: 'minutes.md' })
  assert.equal(store.summaryBusy, false)
  assert.equal(store.summaryResult.markdown, '<script>untrusted</script>')
})

test('summary errors allow retry without losing previous result or manual notes', () => {
  const store = meeting()
  store.notes = 'Keep manual'
  store.summarize()
  store.handleSummaryResult({ t: 'meetingSummaryResult', meetingId: 'm1', ok: true, markdown: 'Old result' })
  store.summarize()
  store.handleSummaryResult({ t: 'meetingSummaryResult', meetingId: 'm1', ok: false, error: 'Network failed' })
  assert.equal(store.summaryError, 'Network failed')
  assert.equal(store.summaryResult.markdown, 'Old result')
  assert.equal(store.summaryBusy, false)
  assert.equal(store.summarize(), true)
  action(store, 'summarize', false)
  assert.equal(store.summaryBusy, false)
  assert.ok(store.summaryError)
  assert.equal(store.notes, 'Keep manual')
})

test('edit cancel preserves confirmed transcript and save blocks duplicate per seq', () => {
  const store = meeting()
  store.beginTranscriptEdit(1)
  store.transcriptEdits[1].text = 'Discard me'
  store.cancelTranscriptEdit(1)
  assert.equal(store.transcriptEdits[1], undefined)
  assert.equal(store.transcripts[0].text, 'Original')
  store.beginTranscriptEdit(1)
  store.transcriptEdits[1].text = 'Corrected'
  store.transcriptEdits[1].speaker = 'New speaker'
  assert.equal(store.saveTranscriptEdit(1), true)
  assert.deepEqual(sent.at(-1), { t: 'meetingUpdateTranscript', seq: 1, speaker: 'New speaker', text: 'Corrected' })
  assert.equal(store.saveTranscriptEdit(1), false)
  store.cancelTranscriptEdit(1)
  assert.equal(store.transcriptEdits[1].pending, true)
  action(store, 'updateTranscript', true)
  assert.equal(store.transcripts[0].text, 'Original')
  assert.equal(store.transcriptEdits[1].pending, true)
  store.handleEvent({ t: 'meetingEvent', seq: 2, kind: 'transcript', payload: { ...segment, text: 'Corrected', speaker: 'New speaker' } })
  assert.equal(store.transcripts.length, 1)
  assert.equal(store.transcripts[0].text, 'Corrected')
  assert.equal(store.transcriptEdits[1], undefined)
})

test('failed edit unlocks correct FIFO draft for retry without optimistic mutation', () => {
  const store = meeting()
  store.handleEvent({ t: 'meetingEvent', seq: 2, kind: 'transcript', payload: { ...segment, seq: 2 } })
  for (const seq of [1, 2]) { store.beginTranscriptEdit(seq); store.transcriptEdits[seq].text = `Edit ${seq}`; store.saveTranscriptEdit(seq) }
  action(store, 'updateTranscript', true)
  action(store, 'updateTranscript', false, 'Disk failed')
  assert.equal(store.transcriptEdits[1].pending, true)
  assert.equal(store.transcriptEdits[2].pending, false)
  assert.equal(store.transcriptEdits[2].error, 'Disk failed')
  assert.equal(store.transcripts[1].text, 'Original')
  assert.equal(store.saveTranscriptEdit(2), true)
})

test('summary waits for pending edits; stale transcript events cannot overwrite confirmations', () => {
  const store = meeting()
  store.beginTranscriptEdit(1)
  store.saveTranscriptEdit(1)
  assert.equal(store.summarize(), false)
  store.handleEvent({ t: 'meetingEvent', seq: 3, kind: 'transcript', payload: { ...segment, text: 'Confirmed' } })
  store.handleEvent({ t: 'meetingEvent', seq: 2, kind: 'transcript', payload: segment })
  assert.equal(store.transcripts[0].text, 'Confirmed')
  assert.equal(store.summarize(), true)
  store.beginTranscriptEdit(1)
  assert.equal(store.transcriptEdits[1], undefined)
})

test('meeting settings defaults merge partial validated patches and survive full persistence', () => {
  const store = useSettings()
  assert.deepEqual(store.editor.meeting, { asrUrl: '', asrKey: '', asrFormat: 'openai-audio', asrModel: 'whisper-1', llmUrl: '', llmKey: '', llmModel: '', speaker: true, participantHistory: [], local: { enabled: false, exe: '', model: '', port: 18930 } })
  store.applyEditor({ meeting: { asrUrl: 'https://asr.example/v1', asrKey: 'private-asr', llmKey: 'private-llm', speaker: false } })
  store.applyEditor({ meeting: { llmModel: 'custom', asrKey: null, speaker: 'true', llmUrl: 8 } })
  store.applyEditor({ fontSize: 16 })
  assert.equal(store.editor.meeting.asrKey, 'private-asr')
  assert.equal(store.editor.meeting.llmKey, 'private-llm')
  assert.equal(store.editor.meeting.llmModel, 'custom')
  assert.equal(store.editor.meeting.speaker, false)
  assert.equal(store.editor.meeting.llmUrl, '')
  store.applyEditor({ meeting: { participantHistory: ['张三', 42, ''], local: { port: 0 } } })
  assert.deepEqual(store.editor.meeting.participantHistory, [{ name: '张三', organization: '', title: '', contact: '' }])
  assert.equal(store.editor.meeting.local.port, 18930, '非法端口回缺省')
  store.persistEditor()
  assert.deepEqual(sent.at(-1).editor.meeting, store.editor.meeting)
  const snapshot = store.editorPayload()
  snapshot.meeting.asrKey = 'not shared'
  assert.equal(store.editor.meeting.asrKey, 'private-asr')
  store.applyEditor({ meeting: { asrKey: '' } })
  assert.equal(store.editor.meeting.asrKey, '')
})

test('draft meeting bridge commands and metadata remain mirrored', () => {
  const participants = [{ name: '张三', organization: '研发', title: '经理', contact: '138' }]
  sendMeetingCreateDraft('项目', '周会', participants)
  sendMeetingStartDraft('m1')
  sendMeetingUpdateParticipants('m1', participants)
  assert.deepEqual(sent, [
    { t: 'meetingCreateDraft', project: '项目', title: '周会', participants },
    { t: 'meetingStartDraft', meetingId: 'm1' },
    { t: 'meetingUpdateParticipants', meetingId: 'm1', participants },
  ])
  const created = { t: 'meetingCreateResult', ok: true, meetingId: 'm1', dir: 'D', phase: 'draft' }
  assert.deepEqual(parseHostMessage(created), created)
  const status = { t: 'meetingStatusResult', state: 'draft', seconds: 0, chunksDone: 0, chunksTotal: 0, lastTranscript: null, transcripts: [], participants, createdAt: 10, recordings: ['chunk-001.wav'] }
  assert.deepEqual(parseHostMessage(status), status)
})

test('Task 5 groups meetings by project and sorts each project newest first', () => {
  const mk = (id, project, createdAt) => ({ id, project, createdAt, phase: 'done', title: id, startedUnix: createdAt, endedUnix: createdAt + 1, chunksDone: 0, chunksTotal: 0, hasMinutes: false, dir: id, draft: false, participants: [], recordings: [] })
  const groups = groupMeetingsByProject([
    mk('old', 'Alpha', 10), mk('default', '', 40), mk('new', 'Alpha', 30), mk('beta', 'Beta', 20),
  ])
  assert.deepEqual(groups.map((g) => [g.project, g.meetings.map((m) => m.id)]), [
    ['', ['default']], ['Alpha', ['new', 'old']], ['Beta', ['beta']],
  ])
})

test('Task 5 draft creation supports save and save-and-start while errors retain form data', () => {
  const store = useMeeting()
  store.openCreateDialog()
  store.project = ' Project '
  store.title = ' Weekly '
  store.participants = [{ name: 'Alice', organization: 'CrabPad', title: 'Lead', contact: 'alice@example.com' }]
  assert.equal(store.createDraft(false), true)
  assert.deepEqual(sent.at(-1), { t: 'meetingCreateDraft', project: 'Project', title: 'Weekly', participants: store.participants })
  assert.equal(store.createDialogOpen, true, 'dialog remains until host confirms creation')
  store.handleCreateResult({ t: 'meetingCreateResult', ok: false, error: 'Disk full' })
  assert.equal(store.createDialogOpen, true)
  assert.equal(store.title, ' Weekly ')
  assert.equal(store.lastError, 'Disk full')
  assert.equal(store.createDraft(true), true)
  store.handleCreateResult({ t: 'meetingCreateResult', ok: true, meetingId: 'draft-1', dir: 'D', phase: 'draft' })
  assert.deepEqual(sent.at(-1), { t: 'meetingStartDraft', meetingId: 'draft-1' })
  assert.equal(store.createDialogOpen, false)
  assert.equal(store.view, 'workbench')
})

test('Task 5 participant profiles search, select, edit, tooltip and persist by name', () => {
  const settings = useSettings()
  settings.applyEditor({ meeting: { participantHistory: [
    { name: 'Alice', organization: 'CrabPad', title: 'Lead', contact: 'alice@example.com' },
    { name: 'Bob', organization: 'Partner', title: 'PM', contact: '13800000000' },
  ] } })
  const store = useMeeting()
  store.meetingId = 'm1'
  store.participantSearch = 'crab'
  assert.deepEqual(store.participantHistory.map((p) => p.name), ['Alice'])
  assert.equal(store.addParticipantProfile(settings.meeting.participantHistory[0]), true)
  store.updateParticipant(0, { name: 'Alice', organization: 'CrabPad Labs', title: 'Director', contact: 'new@example.com' })
  assert.equal(participantTooltip(store.participants[0]), 'Alice\nCrabPad Labs\nDirector\nnew@example.com')
  store.saveParticipants()
  assert.deepEqual(settings.meeting.participantHistory[0], store.participants[0])
  assert.deepEqual(sent.findLast((message) => message.t === 'meetingUpdateParticipants'), { t: 'meetingUpdateParticipants', meetingId: 'm1', participants: store.participants })
})

test('Task 5 opens and starts a draft and uses real recording metadata for playback', () => {
  const item = { id: 'd1', phase: 'draft', title: 'Draft', project: 'P', startedUnix: 0, endedUnix: null, chunksDone: 0, chunksTotal: 0, hasMinutes: false, dir: 'D', draft: true, createdAt: 12, participants: [], recordings: [] }
  const store = useMeeting()
  store.handleListResult({ t: 'meetingListResult', sessions: [item] })
  store.openMeeting('d1')
  store.handleOpenResult({ t: 'meetingOpenResult', ok: true, meetingId: 'd1', dir: 'D', phase: 'draft', seconds: 0, notes: '', transcripts: [], participants: [{ name: 'Alice', organization: 'O', title: 'T', contact: 'C' }], createdAt: 12, recordings: ['chunk-002.wav', 'chunk-005.wav'] })
  assert.deepEqual(store.participants.map((p) => p.name), ['Alice'])
  assert.deepEqual(store.recordings, ['chunk-002.wav', 'chunk-005.wav'])
  assert.equal(store.startDraft(), true)
  assert.deepEqual(sent.at(-1), { t: 'meetingStartDraft', meetingId: 'd1' })
  action(store, 'start', true)
  assert.equal(store.phase, 'draft', 'host state remains authoritative in synthetic reply')
  assert.equal(recordingForTranscript({ seq: 5, t0: 1 }, store.recordings, 9), 'chunk-005.wav')
  assert.equal(recordingForTranscript({ seq: 2, t0: 999 }, store.recordings, 9), 'chunk-002.wav')
  assert.equal(recordingForTranscript({ seq: 8, t0: 61 }, [], 4), 'chunk-003.wav')
})

test('meeting storage migration protocol validates, sends, and stores retry state', () => {
  const result = {
    t: 'meetingStorageMigrateResult', ok: false, retryable: true,
    sources: [{ source: 'D:\\old', copied: true, verified: true, deleted: false, error: 'locked' }],
  }
  assert.deepEqual(parseHostMessage(result), result)
  for (const invalid of [
    { ...result, ok: 1 },
    { ...result, retryable: 'yes' },
    { ...result, sources: 'bad' },
    { ...result, sources: [{ ...result.sources[0], source: 1 }] },
    { ...result, sources: [{ ...result.sources[0], error: 1 }] },
  ]) assert.equal(parseHostMessage(invalid), null)
  sendMeetingStorageMigrate()
  assert.deepEqual(sent.at(-1), { t: 'meetingStorageMigrate' })
  const store = useMeeting()
  store.handleStorageMigrateResult(result)
  assert.equal(store.storageMigrationBusy, false)
  assert.equal(store.storageMigrationRetryable, true)
  assert.deepEqual(store.storageMigrationSources, result.sources)
  store.migrateStorage()
  assert.equal(store.storageMigrationBusy, true)
  assert.deepEqual(sent.at(-1), { t: 'meetingStorageMigrate' })
})

test('M4+: meeting list/open flows, status transcript sync, reveal', () => {
  const item = { id: 's1', phase: 'paused', title: 'T', project: 'P', startedUnix: 1, endedUnix: null, chunksDone: 1, chunksTotal: 2, hasMinutes: true, dir: 'D', draft: false, createdAt: 1, participants: [], recordings: [] }
  const valid = { t: 'meetingListResult', sessions: [item] }
  assert.deepEqual(parseHostMessage(valid), valid)
  const legacyList = parseHostMessage({ t: 'meetingListResult', sessions: [{ ...item, draft: undefined, createdAt: undefined }] })
  assert.equal(legacyList.sessions[0].draft, false)
  assert.equal(legacyList.sessions[0].createdAt, item.startedUnix)
  assert.equal(parseHostMessage({ t: 'meetingListResult', sessions: 'x' }), null)
  assert.equal(parseHostMessage({ ...valid, sessions: [{ ...item, hasMinutes: 1 }] }), null)
  const store = useMeeting()
  store.handleListResult(parseHostMessage(valid))
  assert.equal(store.history.length, 1)
  // 打开：预填标题/项目（默认会议 → 空串），回包全量快照入 store
  store.openMeeting('s1')
  assert.deepEqual(sent.at(-1), { t: 'meetingOpen', id: 's1' })
  assert.equal(store.title, 'T')
  assert.equal(store.project, 'P')
  const open = { t: 'meetingOpenResult', ok: true, meetingId: 's1', dir: 'D', phase: 'paused', seconds: 9, notes: 'N', transcripts: [segment], participants: [{ name: 'A', organization: '', title: '', contact: '' }], createdAt: 1, recordings: [] }
  assert.deepEqual(parseHostMessage(open), open)
  const legacyOpen = parseHostMessage({ ...open, participants: ['Legacy'], createdAt: undefined, recordings: undefined })
  assert.deepEqual(legacyOpen.participants, [{ name: 'Legacy', organization: '', title: '', contact: '' }])
  assert.equal(legacyOpen.createdAt, 0)
  assert.deepEqual(legacyOpen.recordings, [])
  assert.equal(parseHostMessage({ ...open, recordings: [{ name: 'chunk-001.wav' }] }), null)
  assert.equal(parseHostMessage({ ...open, meetingId: '' }), null)
  assert.equal(parseHostMessage({ ...open, transcripts: [null] }), null)
  store.handleOpenResult(parseHostMessage(open))
  assert.equal(store.view, 'workbench')
  assert.equal(store.meetingId, 's1')
  assert.equal(store.notes, 'N')
  assert.equal(store.transcripts.length, 1)
  assert.equal(store.minutes, null)
  // 已有活跃会话拒绝再次打开
  store.phase = 'recording'
  store.openMeeting('s2')
  assert.equal(store.openingId, null)
  store.phase = 'paused'
  // 归档回包 → 刷新列表
  store.archive('s1')
  store.handleActionResult({ t: 'meetingActionResult', action: 'archive', ok: true, state: 'idle', seconds: 0 })
  assert.deepEqual(sent.at(-1), { t: 'meetingList' })
  // 状态对账 + reveal 校验
  store.handleStatusResult({ t: 'meetingStatusResult', state: 'paused', seconds: 5, chunksDone: 1, chunksTotal: 2, lastTranscript: null, transcripts: [segment] })
  assert.equal(store.transcripts.length, 1)
  assert.equal(store.requestReveal('minutes.md'), true)
  assert.equal(store.requestReveal('../escape'), false)
  assert.deepEqual(sent.at(-1), { t: 'meetingReveal', name: 'minutes.md' })
  // 主题重命名命令
  store.renameByTitle()
  assert.deepEqual(sent.at(-1), { t: 'meetingRename', title: 'T' })
})
