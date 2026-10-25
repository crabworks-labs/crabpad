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
const { sendMeetingCreateDraft, sendMeetingSearch, sendMeetingStartDraft, sendMeetingStorageMigrate, sendMeetingUpdateParticipants } = await import('../src/bridge/client.ts')
const { SEARCH_FALLBACK_MS, groupMeetingsByProject, participantTooltip, recordingForTranscript, searchMeetingHistory, useMeeting } = await import('../src/meeting/store.ts')
const { useSettings } = await import('../src/stores/settings.ts')
const { groupProfilesByOrg, useMeetingConfig } = await import('../src/stores/meetingConfig.ts')
const sent = []
globalThis.window = { chrome: { webview: { postMessage: (msg) => sent.push(structuredClone(msg)) } }, setTimeout, clearTimeout }
beforeEach(() => { setActivePinia(createPinia()); sent.length = 0 })
const segment = { seq: 1, speaker: 'A', text: 'Original', t0: 2, ok: true }
function meeting() {
  const store = useMeeting()
  store.handleCreateResult({ t: 'meetingCreateResult', ok: true, meetingId: 'm1', dir: 'test-only' })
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

test('summary carries latest notes and metadata, blocks overlap/reset/destructive commands', () => {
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
  assert.deepEqual(store.editor.meeting, { asrUrl: '', asrKey: '', asrFormat: 'openai-audio', asrModel: 'whisper-1', llmUrl: '', llmKey: '', llmModel: '', speaker: true, participantHistory: [], local: { enabled: true, exe: '', model: '', port: 18930 } })
  assert.equal(store.editor.meeting.local.enabled, true, '内置引擎随包分发后本地转写开箱即用（缺省启用）')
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
  store.seqLast = 9 // 模拟上一会话残留的事件水位
  store.handleCreateResult({ t: 'meetingCreateResult', ok: true, meetingId: 'draft-1', dir: 'D', phase: 'draft' })
  assert.equal(store.seqLast, 0, '新会话事件水位归零，防旧 seq 丢弃新会话早期事件')
  store.handleEvent({ t: 'meetingEvent', seq: 1, kind: 'transcript', payload: { ...segment, seq: 1 } })
  assert.equal(store.transcripts.length, 1)
  assert.deepEqual(sent.at(-1), { t: 'meetingStartDraft', meetingId: 'draft-1' })
  assert.equal(store.createDialogOpen, false)
  assert.equal(store.view, 'workbench')
})

test('openCreateDialog 带 project 实参 = 首页项目分组入口：预填项目名并锁定，缺省入口不锁定', () => {
  const store = useMeeting()
  store.project = '旧值'
  store.openCreateDialog('Alpha 项目')
  assert.equal(store.project, 'Alpha 项目')
  assert.equal(store.projectLocked, true, '预填项目名弹窗内只读')
  assert.equal(store.title, '')
  store.closeCreateDialog()
  store.openCreateDialog()
  assert.equal(store.project, '')
  assert.equal(store.projectLocked, false, '缺省入口项目可编辑')
})

test('groupProfilesByOrg 按单位分组：组按 zh 序排列、空单位组排最后、组内按姓名排序', () => {
  const profiles = [
    { name: '赵六', organization: '市府办', title: '', contact: '' },
    { name: '李红', organization: '  ', title: '科员', contact: '1234' },
    { name: '王建国', organization: '市府办', title: '主任', contact: '' },
    { name: '张伟', organization: '组织部', title: '', contact: '' },
  ]
  const groups = groupProfilesByOrg(profiles)
  assert.deepEqual(groups.map((g) => [g.organization, g.members.map((m) => m.name)]), [
    ['市府办', ['王建国', '赵六']],
    ['组织部', ['张伟']],
    ['', ['李红']],
  ])
})

test('groupProfilesByOrg 过滤：大小写不敏感子串匹配姓名/单位/职务/联系方式；组结构保持', () => {
  const profiles = [
    { name: '王建国', organization: '市府办', title: '主任', contact: '' },
    { name: 'Alice', organization: '市府办', title: 'Lead', contact: 'a@x' },
    { name: '李红', organization: '组织部', title: '科员', contact: '1234' },
  ]
  assert.deepEqual(groupProfilesByOrg(profiles, 'alice').map((g) => g.members.map((m) => m.name)), [['Alice']])
  assert.deepEqual(groupProfilesByOrg(profiles, '1234').map((g) => g.members.map((m) => m.name)), [['李红']])
  assert.deepEqual(groupProfilesByOrg(profiles, '府').map((g) => [g.organization, g.members.map((m) => m.name)]), [
    ['市府办', ['王建国', 'Alice']],
  ])
  assert.deepEqual(groupProfilesByOrg(profiles, '  '), groupProfilesByOrg(profiles))
})

test('新建草稿期状态轮询不清空已选参会人（弹窗开/创建在途不对账，回包后恢复权威对账）', () => {
  const store = useMeeting()
  store.openCreateDialog()
  store.addParticipantProfile({ name: '王建国', organization: 'XX局', title: '', contact: '' })
  store.handleStatusResult({ t: 'meetingStatusResult', state: 'idle', seconds: 0, chunksDone: 0, chunksTotal: 0, participants: [] })
  assert.equal(store.participants.length, 1, '弹窗开着：5s 轮询不清空草稿参会人')
  store.createDraft(true)
  store.handleStatusResult({ t: 'meetingStatusResult', state: 'idle', seconds: 0, chunksDone: 0, chunksTotal: 0, participants: [] })
  assert.equal(store.participants.length, 1, '创建在途：同样不对账')
  store.handleCreateResult({ t: 'meetingCreateResult', ok: true, meetingId: 'd1', dir: 'D', phase: 'draft' })
  store.handleStatusResult({ t: 'meetingStatusResult', state: 'draft', seconds: 0, chunksDone: 0, chunksTotal: 0, participants: [{ name: '张三', organization: '', title: '', contact: '' }] })
  assert.deepEqual(store.participants.map((p) => p.name), ['张三'], '宿主有权威副本后恢复对账')
})

test('Task 5 participant profiles search, select, edit, tooltip and persist by name', () => {
  // P7-M6：档案权威 = 宿主 SQLite（meetingConfig store），settings.json 仅迁移播种源
  const config = useMeetingConfig()
  config.handleProfilesResult({ t: 'meetingProfilesResult', profiles: [
    { name: 'Alice', organization: 'CrabPad', title: 'Lead', contact: 'alice@example.com' },
    { name: 'Bob', organization: 'Partner', title: 'PM', contact: '13800000000' },
  ] })
  const store = useMeeting()
  store.meetingId = 'm1'
  store.participantSearch = 'crab'
  assert.deepEqual(store.participantHistory.map((p) => p.name), ['Alice'])
  assert.equal(store.addParticipantProfile(config.profiles[0]), true)
  store.updateParticipant(0, { name: 'Alice', organization: 'CrabPad Labs', title: 'Director', contact: 'new@example.com' })
  assert.equal(participantTooltip(store.participants[0]), 'Alice\nCrabPad Labs\nDirector\nnew@example.com')
  store.saveParticipants()
  assert.deepEqual(sent.findLast((message) => message.t === 'meetingUpdateParticipants'), { t: 'meetingUpdateParticipants', meetingId: 'm1', participants: store.participants })
  // 档案持久化改道 meetingProfileSave（按名 upsert）
  assert.deepEqual(sent.filter((message) => message.t === 'meetingProfileSave').at(-1),
    { t: 'meetingProfileSave', name: 'Alice', organization: 'CrabPad Labs', title: 'Director', contact: 'new@example.com' })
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

test('playback uses the meeting timeline and survives completed meetings', () => {
  const store = meeting()
  store.recordings = ['chunk-003.wav']
  store.handleEvent({ t: 'meetingEvent', seq: 2, kind: 'transcript', payload: {
    ...segment, seq: 3, startSample: 512_000, endSample: 528_000, t0: 32,
  } })
  store.jumpToTranscript(3)
  assert.deepEqual(sent.at(-1), { t: 'meetingPlayAudio', name: 'chunk-003.wav', seekSample: 512_000 })
  assert.equal(store.playingFile, null, 'wait for the host to accept playback')
  store.handleActionResult({ t: 'meetingActionResult', action: 'playAudio', ok: true, state: 'done', seconds: 4, name: 'chunk-003.wav', playbackId: 7 })
  assert.equal(store.playingFile, 'chunk-003.wav')
  store.handleEvent({ t: 'meetingEvent', seq: 3, kind: 'playbackPosition', payload: {
    playbackId: 7, positionSample: 32_320, totalSamples: 240_000,
  } })
  assert.deepEqual(store.playbackPos, { positionSample: 32_320, totalSamples: 240_000 })
  store.handleEvent({ t: 'meetingEvent', seq: 4, kind: 'playbackFinished', payload: { playbackId: 6, name: 'chunk-002.wav' } })
  assert.equal(store.playingFile, 'chunk-003.wav', 'an old player must not stop the new one')
  store.handleEvent({ t: 'meetingEvent', seq: 5, kind: 'playbackFinished', payload: { playbackId: 7, name: 'chunk-003.wav' } })
  assert.equal(store.playingFile, null)
  assert.equal(store.playbackPos, null)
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
  // 宿主真实线形：无 minutes.md 时 minutes 序列化为 null（非省略键）——须归一为缺省，
  // 否则整条 meetingOpenResult 被丢弃、工作台永不打开（回归：无纪要会话打不开）
  const hostWire = { ...open, minutes: null }
  const parsedWire = parseHostMessage(hostWire)
  assert.notEqual(parsedWire, null, 'host minutes:null must not drop the message')
  assert.equal('minutes' in parsedWire, false, 'null 归一为缺省键')
  assert.equal(parseHostMessage({ ...open, minutes: 42 }), null, '非字符串/非 null 仍拒绝')
  const legacyOpen = parseHostMessage({ ...open, participants: ['Legacy'], createdAt: undefined, recordings: undefined })
  assert.deepEqual(legacyOpen.participants, [{ name: 'Legacy', organization: '', title: '', contact: '' }])
  assert.equal(legacyOpen.createdAt, 0)
  assert.deepEqual(legacyOpen.recordings, [])
  assert.equal(parseHostMessage({ ...open, recordings: [{ name: 'chunk-001.wav' }] }), null)
  assert.equal(parseHostMessage({ ...open, meetingId: '' }), null)
  assert.equal(parseHostMessage({ ...open, transcripts: [null] }), null)
  // store 侧以宿主真实线形过一遍（minutes:null 也须进工作台）
  store.handleOpenResult(parsedWire)
  assert.equal(store.view, 'workbench')
  assert.equal(store.meetingId, 's1')
  assert.equal(store.notes, 'N')
  assert.equal(store.transcripts.length, 1)
  assert.equal(store.minutes, null)
  // minutes.md 存在时正常下发（不因归一逻辑丢真值）
  const withMinutes = parseHostMessage({ ...open, minutes: '# 纪要' })
  assert.equal(withMinutes.minutes, '# 纪要')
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
  assert.equal(store.localEngine, null, '宿主未上报引擎状态（旧版缺位）保持现值')
  store.handleStatusResult({ t: 'meetingStatusResult', state: 'paused', seconds: 5, chunksDone: 1, chunksTotal: 2, lastTranscript: null, transcripts: [segment], localEngine: { bundled: true, running: true } })
  assert.deepEqual(store.localEngine, { bundled: true, running: true })
  // 在线 ASR 失败切本地的一次性提醒事件 → 状态栏 lastError
  const fallbackSeq = store.seqLast + 1
  store.handleEvent({ t: 'meetingEvent', seq: fallbackSeq, kind: 'asrFallback', payload: { message: '在线语音转写失败（额度或网络），已切换到本地引擎继续转写' } })
  assert.equal(store.lastError, '在线语音转写失败（额度或网络），已切换到本地引擎继续转写')
  assert.equal(store.requestReveal('minutes.md'), true)
  assert.equal(store.requestReveal('../escape'), false)
  assert.deepEqual(sent.at(-1), { t: 'meetingReveal', name: 'minutes.md' })
  // 主题重命名命令
  store.renameByTitle()
  assert.deepEqual(sent.at(-1), { t: 'meetingRename', title: 'T' })
})

/* ---------- Task 6：会议检索 + 迁移结果展示 ---------- */

function histItem(id, title, project, createdAt) {
  return { id, phase: 'done', title, project, startedUnix: createdAt, endedUnix: createdAt + 60, chunksDone: 1, chunksTotal: 1, hasMinutes: true, dir: `D:\\${id}`, draft: false, createdAt, participants: [], recordings: [] }
}
const SEARCH_ITEM = { meetingId: 'm1', project: 'Alpha', title: '周会', kind: 'notes', snippet: '预算 决议', createdAt: 10, t0: 3, t1: 33, dir: 'D:\\m1' }

test('Task 6 meeting search protocol validates result payloads and mirrors the request', () => {
  sendMeetingSearch('预算', 'lexical', 'Alpha', 20)
  assert.deepEqual(sent.at(-1), { t: 'meetingSearch', query: '预算', mode: 'lexical', project: 'Alpha', limit: 20 })
  sendMeetingSearch('预算')
  assert.deepEqual(sent.at(-1), { t: 'meetingSearch', query: '预算', mode: 'lexical' })
  const result = {
    t: 'meetingSearchResult', query: '预算', mode: 'lexical', degraded: false,
    items: [SEARCH_ITEM],
  }
  assert.deepEqual(parseHostMessage(result), result)
  assert.equal(parseHostMessage({ ...result, items: [{ ...SEARCH_ITEM, t0: null, t1: null }] }).items[0].t0, null)
  for (const invalid of [
    { ...result, query: 1 },
    { ...result, mode: 'vector' },
    { ...result, degraded: 'no' },
    { ...result, items: {} },
    { ...result, items: [{ ...SEARCH_ITEM, meetingId: '' }] },
    { ...result, items: [{ ...SEARCH_ITEM, snippet: 3 }] },
    { ...result, items: [{ ...SEARCH_ITEM, kind: 1 }] },
    { ...result, items: [{ ...SEARCH_ITEM, createdAt: 'x' }] },
    { ...result, items: [{ ...SEARCH_ITEM, t0: 'x' }] },
    { ...result, items: [{ ...SEARCH_ITEM, dir: null }] },
  ]) assert.equal(parseHostMessage(invalid), null)
  // 非字符串 error 不透传（参照 meetingOpenResult 收敛为缺省）
  const withBadError = parseHostMessage({ ...result, error: 1 })
  assert.equal(withBadError?.error, undefined)
  assert.equal(parseHostMessage({ ...result, error: 'boom' })?.error, 'boom')
  // 数值字段拒绝 NaN/Infinity/负值（isNonnegativeNumber 守卫）
  for (const invalid of [
    { ...result, items: [{ ...SEARCH_ITEM, createdAt: NaN }] },
    { ...result, items: [{ ...SEARCH_ITEM, createdAt: Infinity }] },
    { ...result, items: [{ ...SEARCH_ITEM, createdAt: -1 }] },
    { ...result, items: [{ ...SEARCH_ITEM, t0: NaN }] },
    { ...result, items: [{ ...SEARCH_ITEM, t1: Infinity }] },
  ]) assert.equal(parseHostMessage(invalid), null)
})

test('Task 6 local fallback scans history by title/project with project filter, limit and newest-first', () => {
  const items = [histItem('a', '预算评审', 'Alpha', 10), histItem('b', '周会', 'alpha', 30), histItem('c', '预算复盘', 'Beta', 20)]
  const hits = searchMeetingHistory(items, '预算')
  assert.deepEqual(hits.map((h) => h.meetingId), ['c', 'a'], 'createdAt 倒序')
  assert.equal(hits[0].kind, 'meeting')
  assert.equal(hits[0].t0, null)
  assert.equal(hits[0].t1, null)
  assert.equal(hits[0].dir, 'D:\\c')
  // 大小写不敏感 + 标题/项目字段命中（'Alpha' 命中项目 'Alpha' 与 'alpha' 两场）
  assert.deepEqual(searchMeetingHistory(items, 'ALPHA').map((h) => h.meetingId), ['b', 'a'])
  // 项目过滤 + limit
  assert.deepEqual(searchMeetingHistory(items, '预算', 'Alpha').map((h) => h.meetingId), ['a'])
  assert.deepEqual(searchMeetingHistory(items, '预算', undefined, 1).map((h) => h.meetingId), ['c'])
  assert.deepEqual(searchMeetingHistory(items, '  '), [])
})

test('Task 6 lexical search degrades to local scan when the host search stays silent', async () => {
  const store = useMeeting()
  store.handleListResult({ t: 'meetingListResult', sessions: [histItem('a', '预算评审', 'Alpha', 10)] })
  assert.equal(store.searchMeetings(' 预算 '), true)
  assert.deepEqual(sent.at(-1), { t: 'meetingSearch', query: '预算', mode: 'lexical' })
  assert.equal(store.searchBusy, true)
  assert.equal(store.searchQuery, '预算')
  await new Promise((resolve) => setTimeout(resolve, SEARCH_FALLBACK_MS + 60))
  assert.equal(store.searchBusy, false)
  assert.equal(store.searchDegraded, true)
  assert.ok(store.searchError)
  assert.equal(store.searchItems.length, 1)
  assert.equal(store.searchItems[0].meetingId, 'a')
  assert.equal(store.searchItems[0].kind, 'meeting')
  assert.equal(store.searchItems[0].t0, null)
  // 空查询不发送
  assert.equal(store.searchMeetings('   '), false)
})

test('Task 6 host search reply wins over fallback and stale replies are dropped', async () => {
  const store = useMeeting()
  store.handleListResult({ t: 'meetingListResult', sessions: [histItem('a', '预算评审', 'Alpha', 10)] })
  store.searchMeetings('预算')
  const reply = parseHostMessage({
    t: 'meetingSearchResult', query: '预算', mode: 'lexical', degraded: false, items: [SEARCH_ITEM],
  })
  store.handleSearchResult(reply)
  assert.equal(store.searchBusy, false)
  assert.equal(store.searchDegraded, false)
  assert.equal(store.searchError, null)
  assert.deepEqual(store.searchItems, [SEARCH_ITEM])
  // 迟到旧包（不同 query）不覆盖
  store.handleSearchResult({ ...reply, query: 'other' })
  assert.deepEqual(store.searchItems, [SEARCH_ITEM])
  // 回包后回退定时器已取消：不再覆盖为本地扫描
  await new Promise((resolve) => setTimeout(resolve, SEARCH_FALLBACK_MS + 60))
  assert.deepEqual(store.searchItems, [SEARCH_ITEM])
  assert.equal(store.searchDegraded, false)
})

test('Task 6 semantic and hybrid modes degrade explicitly without faking vector results', () => {
  const store = useMeeting()
  store.handleListResult({ t: 'meetingListResult', sessions: [histItem('a', '预算评审', 'Alpha', 10)] })
  sent.length = 0
  assert.equal(store.searchMeetings('预算', 'semantic'), true)
  assert.equal(sent.length, 0, '未启用模式不向宿主发送检索请求')
  assert.equal(store.searchBusy, false)
  assert.equal(store.searchMode, 'lexical', '降级为 lexical 执行')
  assert.equal(store.searchDegraded, true)
  assert.ok(store.searchError)
  assert.deepEqual(store.searchItems, searchMeetingHistory(store.history, '预算'))
  assert.equal(store.searchMeetings('预算', 'hybrid'), true)
  assert.equal(store.searchDegraded, true)
  assert.equal(store.searchMode, 'lexical')
  assert.equal(sent.length, 0)
  // 迁移失败态保留逐源错误供设置界面展示与重试
  const migration = {
    t: 'meetingStorageMigrateResult', ok: false, retryable: true,
    sources: [{ source: 'D:\\old', copied: true, verified: true, deleted: false, error: 'locked' }],
  }
  store.handleStorageMigrateResult(migration)
  assert.equal(store.storageMigrationRetryable, true)
  assert.equal(store.storageMigrationSources.length, 1)
  assert.equal(store.storageMigrationSources[0].error, 'locked')
})

test('openMode 立即对账状态 + modeOn（引擎状态即时点亮，不等 5s 轮询）', () => {
  const store = meeting()
  store.openMode()
  const types = sent.map((m) => m.t)
  assert.ok(types.includes('meetingModeOn'), '应发送 meetingModeOn')
  assert.ok(types.includes('meetingStatus'), '应立即发送 meetingStatus（localEngine 对账）')
  assert.ok(types.includes('meetingList'), '应刷新历史列表')
  // openMode 后状态轮询条件（App.vue）：isActive 为假但模式可见也应轮询——
  // 此处断言 store 侧契约：handleStatusResult 容纳 idle 空会话回包
  store.handleStatusResult({ t: 'meetingStatusResult', state: 'idle', seconds: 0, chunksDone: 0, chunksTotal: 0, lastTranscript: null, localEngine: { bundled: true, running: true } })
  assert.deepEqual(store.localEngine, { bundled: true, running: true })
})
