import { test, describe, after, beforeEach } from 'node:test'
import assert from 'node:assert/strict'
import { registerHooks } from 'node:module'
import { existsSync, readFileSync } from 'node:fs'
import { createPinia, setActivePinia } from 'pinia'
import { fileURLToPath } from 'node:url'
import { dirname, join } from 'node:path'

await describe("ASR engine settings", async () => {
  // Match Vite's extensionless TypeScript imports without adding a test dependency.
  const moduleHooks = registerHooks({
    resolve(specifier, context, nextResolve) {
      if (specifier.startsWith('.') && context.parentURL) {
        const url = new URL(`${specifier}.ts`, context.parentURL)
        if (existsSync(url)) return nextResolve(url.href, context)
      }
      return nextResolve(specifier, context)
    },
  })
  after(() => moduleHooks.deregister())
  const { parseHostMessage } = await import('../src/bridge/protocol.ts')

  /** 会议设置回包（宿主线形：meetingSettingsResult.settings.local） */
  function settingsResult(local) {
    return {
      t: 'meetingSettingsResult',
      settings: {
        asrUrl: '', asrKey: '', asrFormat: 'openai-audio', asrModel: 'whisper-1',
        llmUrl: '', llmKey: '', llmModel: '', speaker: false, storageDir: '',
        local,
      },
    }
  }

  test('meeting settings local.engine: sherpa is default; explicit whisper kept; invalid normalized to sherpa', () => {
    // 显式 sherpa
    const sherpa = parseHostMessage(settingsResult({ enabled: true, engine: 'sherpa', exe: '', model: '', port: 18930 }))
    assert.equal(sherpa?.settings?.local?.engine, 'sherpa')
    // 旧宿主无 engine 键（本构建只有内嵌 sherpa，缺省归一 sherpa）
    const legacy = parseHostMessage(settingsResult({ enabled: true, exe: '', model: '', port: 18930 }))
    assert.equal(legacy?.settings?.local?.engine, 'sherpa')
    // 非法值归一 sherpa（不回退到本构建不支持的后端）
    const bogus = parseHostMessage(settingsResult({ enabled: true, engine: 'bogus', exe: '', model: '', port: 18930 }))
    assert.equal(bogus?.settings?.local?.engine, 'sherpa')
  })

  test('meetingStatusResult.localEngine: kind optional (legacy host), valid kinds kept, invalid dropped', () => {
    // lastTranscript 为协议必带键（null/string），否则整条拒绝（与引擎无关的既有契约）
    const base = { t: 'meetingStatusResult', state: 'idle', seconds: 0, chunksDone: 0, chunksTotal: 0, lastTranscript: null, transcripts: [], participants: [], recordings: [], createdAt: 0 }
    // 旧宿主：无 kind 键也合法
    const legacy = parseHostMessage({ ...base, localEngine: { bundled: true, running: false } })
    assert.equal(legacy?.localEngine?.bundled, true)
    assert.equal(legacy?.localEngine?.kind, undefined)
    // 新宿主：kind 回传
    const sherpa = parseHostMessage({ ...base, localEngine: { bundled: true, running: false, kind: 'sherpa' } })
    assert.equal(sherpa?.localEngine?.kind, 'sherpa')
    // 非法 kind 丢弃该键、保留其余字段（不整条拒绝）
    const bogus = parseHostMessage({ ...base, localEngine: { bundled: true, running: false, kind: 42 } })
    assert.equal(bogus?.localEngine?.kind, undefined)
    assert.equal(bogus?.localEngine?.bundled, true)
  })

  test('meetingStatusResult capability flags: supported/llmSupported pass through; legacy host stays undefined', () => {
    const base = { t: 'meetingStatusResult', state: 'idle', seconds: 0, chunksDone: 0, chunksTotal: 0, lastTranscript: null, transcripts: [], participants: [], recordings: [], createdAt: 0 }
    // V 线宿主：本构建无 ASR/LLM 运行时（如实上报 false）
    const native = parseHostMessage({
      ...base,
      localEngine: { bundled: false, running: false, supported: false },
      llmConfigured: false,
      llmSupported: false,
    })
    assert.equal(native?.localEngine?.supported, false)
    assert.equal(native?.llmSupported, false)
    // 旧宿主缺省：能力键缺位（前端按「包含」处理），不能被伪造成 false
    const legacy = parseHostMessage({ ...base, localEngine: { bundled: true, running: false }, llmConfigured: true })
    assert.equal(legacy?.localEngine?.supported, undefined)
    assert.equal(legacy?.llmSupported, undefined)
    // 非布尔值丢弃（不整条拒绝）
    const bogus = parseHostMessage({ ...base, localEngine: { bundled: true, running: false, supported: 'no' }, llmSupported: 1 })
    assert.equal(bogus?.localEngine?.supported, undefined)
    assert.equal(bogus?.llmSupported, undefined)
  })

  test('localEngineTextKey: unsupported wins over running/bundled; legacy shapes unchanged', async () => {
    const { localEngineTextKey } = await import('../src/meeting/store.ts')
    // 未上报：中性「引擎状态」
    assert.equal(localEngineTextKey(null), 'st.localAsrStatus')
    // 本构建未包含 ASR：即便宿主误报 bundled/running 也不得再说「未检测到内置引擎 → 云端/手填」
    assert.equal(localEngineTextKey({ bundled: true, running: true, supported: false }), 'st.localAsrUnsupported')
    // 旧宿主/包含 ASR 的构建：原三级语义不变
    assert.equal(localEngineTextKey({ bundled: true, running: true }), 'st.localAsrRunning')
    assert.equal(localEngineTextKey({ bundled: true, running: false }), 'st.localAsrBundled')
    assert.equal(localEngineTextKey({ bundled: false, running: false }), 'st.localAsrMissing')
  })
})

await describe("Recording state and transcript edits", async () => {
  const globals = ["window"]
  const originals = globals.map(name => Object.getOwnPropertyDescriptor(globalThis, name))
  after(() => globals.forEach((name, index) => {
    const original = originals[index]
    if (original) Object.defineProperty(globalThis, name, original)
    else delete globalThis[name]
  }))

  // Match Vite's extensionless TypeScript imports without adding a test dependency.
  const moduleHooks = registerHooks({
    resolve(specifier, context, nextResolve) {
      if (specifier.startsWith('.') && context.parentURL) {
        const url = new URL(`${specifier}.ts`, context.parentURL)
        if (existsSync(url)) return nextResolve(url.href, context)
      }
      return nextResolve(specifier, context)
    },
  })
  after(() => moduleHooks.deregister())
  const { parseHostMessage } = await import('../src/bridge/protocol.ts')
  const { DEFAULT_PROJECT, useMeeting } = await import('../src/meeting/store.ts')
  const sent = []
  globalThis.window = { chrome: { webview: { postMessage: (msg) => sent.push(structuredClone(msg)) } }, setTimeout, clearTimeout }
  beforeEach(() => { setActivePinia(createPinia()); sent.length = 0 })

  function meeting() {
    const store = useMeeting()
    store.handleCreateResult({ t: 'meetingCreateResult', ok: true, meetingId: 'm1', dir: 'test-only' })
    return store
  }
  function action(store, name, ok, error) {
    store.handleActionResult({ t: 'meetingActionResult', action: name, ok, state: store.phase, seconds: 4, error })
  }

  test('review_meeting_b6 refreshes the open directory only for its verified moved source', () => {
    const store = meeting()
    const old = 'D:\\source\\P\\20260101\\renamed'
    const moved = 'D:\\destination\\P\\20260101\\renamed'
    store.dir = old
    const row = { id: 'm1', project: 'P', phase: 'draft', dir: moved }
    const receipt = (source, ok) => ({
      t: 'meetingStorageMigrateResult', ok, retryable: !ok,
      sources: [{ source, copied: ok, verified: ok, deleted: ok, error: ok ? null : '目录冲突' }],
    })
    for (const r of [receipt('D:/source', false), receipt('D:/sour', true)]) {
      store.handleStorageMigrateResult(r)
      store.handleListResult({ t: 'meetingListResult', sessions: [row] })
      assert.equal(store.dir, old, '失败源、仅同前缀的源不能改当前会话的显示目录')
    }
    store.handleStorageMigrateResult(receipt('d:/SOURCE', true))
    store.handleListResult({ t: 'meetingListResult', sessions: [
      { ...row, dir: 'D:\\destination\\Other\\20260101\\renamed' }, row,
    ] })
    assert.equal(store.dir, moved, '同时间戳 id 不能取错项目；重命名后的会话目录也须匹配')
  })

  test('pending placeholder survives status reconciliation until transcript event arrives', () => {
    const store = meeting()
    store.phase = 'recording'
    // chunkDone 占位卡（切片已入队，转写未回）
    store.handleEvent({ t: 'meetingEvent', seq: 1, kind: 'chunkDone', payload: { seq: 3, t0: 60 } })
    assert.equal(store.transcripts[0].pending, true)
    // 5s 状态轮询全量对账：宿主只有 seq 2 的完成段——占位卡不得被抹掉
    store.handleStatusResult({
      t: 'meetingStatusResult', state: 'recording', seconds: 70, chunksDone: 1, chunksTotal: 2,
      lastTranscript: null,
      transcripts: [{ seq: 2, speaker: '', text: '已完成段', t0: 30, ok: true }],
      participants: [],
    })
    assert.equal(store.transcripts.length, 2, '宿主段 + 占位段并存')
    const pending = store.transcripts.find((s) => s.seq === 3)
    assert.equal(pending?.pending, true, '占位卡在对账后保留')
  })

  test('second edit save failure is not swallowed when first edit confirms first', () => {
    const store = meeting()
    store.handleEvent({ t: 'meetingEvent', seq: 1, kind: 'transcript', payload: { seq: 1, speaker: 'A', text: 'one', t0: 0, ok: true } })
    store.handleEvent({ t: 'meetingEvent', seq: 2, kind: 'transcript', payload: { seq: 2, speaker: 'B', text: 'two', t0: 30, ok: true } })
    store.beginTranscriptEdit(1)
    store.beginTranscriptEdit(2)
    store.transcriptEdits[1].text = 'one-fix'
    store.transcriptEdits[2].text = 'two-fix'
    assert.equal(store.saveTranscriptEdit(1), true)
    assert.equal(store.saveTranscriptEdit(2), true)
    // 宿主先确认第 1 段（transcript 事件先于 actionResult 到达）
    store.handleEvent({ t: 'meetingEvent', seq: 3, kind: 'transcript', payload: { seq: 1, speaker: 'A', text: 'one-fix', t0: 0, ok: true } })
    action(store, 'updateTranscript', true)
    // 第 2 段受理失败：此前该失败被吞、草稿永久 pending
    action(store, 'updateTranscript', false, 'boom')
    assert.equal(store.transcriptEdits[1], undefined, '确认段草稿已清')
    assert.equal(store.transcriptEdits[2].pending, false, '失败段草稿解锁')
    assert.equal(store.transcriptEdits[2].error, 'boom')
    assert.equal(store.hasPendingEdits, false, '纪要按钮不再被永久禁用')
  })

  test('closing mode with an active meeting keeps the local ASR engine alive', () => {
    const store = meeting()
    store.phase = 'recording'
    store.closeMode()
    assert.equal(sent.some((m) => m.t === 'meetingModeOff'), false, '活跃会话最小化不杀引擎')
    store.phase = 'done'
    store.closeMode()
    assert.equal(sent.some((m) => m.t === 'meetingModeOff'), true, '无活动会话退出仍结束引擎')
  })

  test('translateSeg requires llm configured and closes busy on action result', () => {
    const store = meeting()
    assert.equal(store.translateSeq(1), false, 'LLM 未配置拒绝发送')
    assert.equal(sent.some((m) => m.t === 'meetingTranslateSeg'), false)
    store.llmConfigured = true
    assert.equal(store.translateSeq(1), true)
    assert.equal(sent.some((m) => m.t === 'meetingTranslateSeg'), true)
    action(store, 'translateSeg', false, 'timeout')
    assert.equal(store.translateBusySeq, null, '回包收口 busy')
    assert.ok(store.lastError !== null)
  })

  test('retrySeg sends per-seq retranscription and event closes busy', () => {
    const store = meeting()
    assert.equal(store.retrySeq(4), true)
    assert.equal(sent.some((m) => m.t === 'meetingRetrySeg'), true)
    store.handleEvent({ t: 'meetingEvent', seq: 5, kind: 'transcript', payload: { seq: 4, speaker: '', text: 'retry ok', t0: 90, ok: true } })
    assert.equal(store.retryBusySeq, null, 'transcript 事件收口')
  })

  test('status result carries translation and llmConfigured; settings defaults tolerate legacy host', () => {
    const parsed = parseHostMessage({
      t: 'meetingStatusResult', state: 'done', seconds: 10, chunksDone: 1, chunksTotal: 1,
      lastTranscript: null,
      transcripts: [{ seq: 1, speaker: 'A', text: 'hola', t0: 0, ok: true, translation: '你好' }],
      participants: [], llmConfigured: true,
    })
    assert.equal(parsed?.transcripts?.[0]?.translation, '你好')
    assert.equal(parsed?.llmConfigured, true)
    const noLlm = parseHostMessage({
      t: 'meetingStatusResult', state: 'done', seconds: 10, chunksDone: 0, chunksTotal: 0,
      lastTranscript: null, participants: [],
    })
    assert.equal(noLlm?.llmConfigured, undefined, '旧宿主缺省容忍')
    const settings = parseHostMessage({ t: 'meetingSettingsResult', settings: {} })
    assert.equal(settings?.settings.asrLang, 'zh')
    assert.equal(settings?.settings.translateLang, 'off')
    assert.equal(settings?.settings.minutesNormalize, true)
    assert.equal(settings?.settings.local.itn, true)
    // translation 字段形状非法 → 段被拒
    assert.equal(parseHostMessage({
      t: 'meetingStatusResult', state: 'done', seconds: 0, chunksDone: 0, chunksTotal: 0,
      lastTranscript: null, participants: [],
      transcripts: [{ seq: 1, speaker: '', text: 'x', t0: 0, ok: true, translation: 3 }],
    }), null)
  })

  test('successful actions clear stale lastError', () => {
    const store = meeting()
    store.lastError = '旧错误'
    action(store, 'recordOn', true)
    assert.equal(store.lastError, null, '成功动作清除陈旧错误')
  })

  test('default project constant matches host directory naming', () => {
    assert.equal(DEFAULT_PROJECT, '默认会议')
  })
})

await describe("Projects, participants, history and migration", async () => {
  const globals = ["window"]
  const originals = globals.map(name => Object.getOwnPropertyDescriptor(globalThis, name))
  after(() => globals.forEach((name, index) => {
    const original = originals[index]
    if (original) Object.defineProperty(globalThis, name, original)
    else delete globalThis[name]
  }))

  // Match Vite's extensionless TypeScript imports without adding a test dependency.
  const moduleHooks = registerHooks({
    resolve(specifier, context, nextResolve) {
      if (specifier.startsWith('.') && context.parentURL) {
        const url = new URL(`${specifier}.ts`, context.parentURL)
        if (existsSync(url)) return nextResolve(url.href, context)
      }
      return nextResolve(specifier, context)
    },
  })
  after(() => moduleHooks.deregister())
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
})

await describe("Minutes Markdown", async () => {
  // Match Vite's extensionless TypeScript imports without adding a test dependency.
  const moduleHooks = registerHooks({
    resolve(specifier, context, nextResolve) {
      if (specifier.startsWith('.') && context.parentURL) {
        const url = new URL(`${specifier}.ts`, context.parentURL)
        if (existsSync(url)) return nextResolve(url.href, context)
      }
      return nextResolve(specifier, context)
    },
  })
  after(() => moduleHooks.deregister())

  const { escapeHtml, renderInline, renderMinutesMarkdown } = await import('../src/meeting/markdown.ts')

  test('escapeHtml neutralizes html/script injection before any transformation', () => {
    assert.equal(escapeHtml('<script>alert(1)</script>'), '&lt;script&gt;alert(1)&lt;/script&gt;')
    assert.equal(escapeHtml('<img src=x onerror=alert(1)>'), '&lt;img src=x onerror=alert(1)&gt;')
    assert.equal(escapeHtml('a & "b" \'c\''), 'a &amp; &quot;b&quot; &#39;c&#39;')
  })

  test('renderInline handles bold, italic and inline code on escaped text', () => {
    assert.equal(renderInline('**结论** 与 *备注*'), '<strong>结论</strong> 与 <em>备注</em>')
    assert.equal(renderInline('模型 `whisper-1` 默认'), '模型 <code>whisper-1</code> 默认')
    // 已转义字面量不复活
    assert.equal(renderInline('&lt;b&gt;**x**&lt;/b&gt;'), '&lt;b&gt;<strong>x</strong>&lt;/b&gt;')
  })

  test('renderMinutesMarkdown renders headings, lists, quote, hr', () => {
    const html = renderMinutesMarkdown(
      '# 会议纪要\n\n## 一、要点\n\n- 第一条\n- 第二条\n\n1. 决议甲\n2. 决议乙\n\n---\n\n> [00:12] 张三: 意见\n',
    )
    assert.ok(html.includes('<h1>会议纪要</h1>'))
    assert.ok(html.includes('<h2>一、要点</h2>'))
    assert.ok(html.includes('<ul><li>第一条</li><li>第二条</li></ul>'))
    assert.ok(html.includes('<ol><li>决议甲</li><li>决议乙</li></ol>'))
    assert.ok(html.includes('<hr>'))
    assert.ok(html.includes('<blockquote><p>[00:12] 张三: 意见</p></blockquote>'))
  })

  test('renderMinutesMarkdown renders tables with separator header row', () => {
    const html = renderMinutesMarkdown('| 议题 | 结论 |\n| --- | --- |\n| 预算 | 通过 |\n| 排期 | 待定 |')
    assert.ok(html.includes('<table>'))
    assert.ok(html.includes('<thead><tr><th>议题</th><th>结论</th></tr></thead>'))
    assert.ok(html.includes('<tbody><tr><td>预算</td><td>通过</td></tr><tr><td>排期</td><td>待定</td></tr></tbody>'))
    // 分隔行本身不得出现
    assert.ok(!html.includes('---'))
  })

  test('renderMinutesMarkdown never emits raw html from llm output', () => {
    const html = renderMinutesMarkdown('# 标题 <script>alert(1)</script>\n\n<img src=x onerror=alert(1)>')
    assert.ok(!html.includes('<script>'))
    assert.ok(!html.includes('<img'))
    assert.ok(html.includes('&lt;script&gt;'))
    // 注入payload位于标题内仍按标题文本渲染
    assert.ok(html.includes('<h1>标题 &lt;script&gt;alert(1)&lt;/script&gt;</h1>'))
  })
})

await describe("Playback", async () => {
  const globals = ["window"]
  const originals = globals.map(name => Object.getOwnPropertyDescriptor(globalThis, name))
  after(() => globals.forEach((name, index) => {
    const original = originals[index]
    if (original) Object.defineProperty(globalThis, name, original)
    else delete globalThis[name]
  }))

  // Match Vite's extensionless TypeScript imports without adding a test dependency.
  const moduleHooks = registerHooks({
    resolve(specifier, context, nextResolve) {
      if (specifier.startsWith('.') && context.parentURL) {
        const url = new URL(`${specifier}.ts`, context.parentURL)
        if (existsSync(url)) return nextResolve(url.href, context)
      }
      return nextResolve(specifier, context)
    },
  })
  after(() => moduleHooks.deregister())
  const { parseHostMessage } = await import('../src/bridge/protocol.ts')
  const { sendMeetingAudioMerge } = await import('../src/bridge/client.ts')
  const { FULL_RECORDING_FILE, useMeeting } = await import('../src/meeting/store.ts')
  const sent = []
  globalThis.window = { chrome: { webview: { postMessage: (msg) => sent.push(structuredClone(msg)) } }, setTimeout, clearTimeout }
  beforeEach(() => { setActivePinia(createPinia()); sent.length = 0 })

  /** 宿主线形：打开的 done 会话 + 若干切片 */
  function doneMeeting(store) {
    store.handleCreateResult({ t: 'meetingCreateResult', ok: true, meetingId: 'm1', dir: 'test-only' })
    store.phase = 'done'
    store.chunksTotal = 2
    store.recordings = ['chunk-001.wav', 'chunk-002.wav']
    return store
  }

  test('audio merge message mirror: send shape and result validation', () => {
    sendMeetingAudioMerge()
    assert.deepEqual(sent, [{ t: 'meetingAudioMerge' }])
    const valid = { t: 'meetingAudioMergeResult', meetingId: 'm1', ok: true }
    assert.deepEqual(parseHostMessage(valid), valid)
    assert.equal(parseHostMessage({ t: 'meetingAudioMergeResult', meetingId: 'm1', ok: false, error: '无录音切片' })?.error, '无录音切片')
    for (const invalid of [
      { ...valid, ok: 'yes' },
      { ...valid, error: 3 },
      { t: 'meetingAudioMergeResult', ok: true },
    ]) assert.equal(parseHostMessage(invalid), null)
  })

  test('mergeFullAudio guards: no meeting, active session, no chunks, busy, idempotent ready', () => {
    const store = useMeeting()
    assert.equal(store.mergeFullAudio(), false, '无会话不发送')

    doneMeeting(store)
    assert.equal(store.mergeFullAudio(), true)
    assert.equal(store.fullAudioState, 'merging')
    assert.deepEqual(sent.at(-1), { t: 'meetingAudioMerge' })
    assert.equal(store.mergeFullAudio(), false, 'merging 在途不重发')

    // 恢复录音中 → 进行中不合并
    store.phase = 'recording'
    store.fullAudioState = 'none'
    assert.equal(store.mergeFullAudio(), false)
    store.phase = 'done'

    // 无切片不发送
    store.chunksTotal = 0
    store.recordings = []
    assert.equal(store.mergeFullAudio(), false)
  })

  test('merge result reconciliation: ready on ok, error lands in lastError, late packets from other sessions ignored', () => {
    const store = doneMeeting(useMeeting())
    assert.equal(store.mergeFullAudio(), true)

    store.handleAudioMergeResult({ t: 'meetingAudioMergeResult', meetingId: 'other', ok: true })
    assert.equal(store.fullAudioState, 'merging', '异会话迟到包不串扰')

    store.handleAudioMergeResult({ t: 'meetingAudioMergeResult', meetingId: 'm1', ok: true })
    assert.equal(store.fullAudioState, 'ready')

    // 已 ready 再点幂等（不重发命令，直接可播）
    store.mergeFullAudio()
    assert.equal(sent.filter((m) => m.t === 'meetingAudioMerge').length, 1)

    // 失败回包：复位等待态 + 错误进状态栏
    store.fullAudioState = 'merging'
    store.handleAudioMergeResult({ t: 'meetingAudioMergeResult', meetingId: 'm1', ok: false, error: '切片头异常' })
    assert.equal(store.fullAudioState, 'none')
    assert.equal(store.lastError, '切片头异常')
  })

  test('full audio invalidates on chunk growth / new session, kept across plain status polls', () => {
    const store = doneMeeting(useMeeting())
    store.fullAudioState = 'ready'

    // 普通状态轮询（切片数未变）不失效
    store.handleStatusResult({ t: 'meetingStatusResult', state: 'done', seconds: 10, chunksDone: 2, chunksTotal: 2, lastTranscript: null })
    assert.equal(store.fullAudioState, 'ready')

    // 续录补片（chunkDone）→ 失效重建
    store.handleEvent({ t: 'meetingEvent', seq: 5, kind: 'chunkDone', payload: { seq: 3, t0: 60 } })
    assert.equal(store.fullAudioState, 'none')

    // 状态轮询切片数变化（恢复重转对账）同样失效
    store.fullAudioState = 'ready'
    store.handleStatusResult({ t: 'meetingStatusResult', state: 'done', seconds: 10, chunksDone: 3, chunksTotal: 3, lastTranscript: null })
    assert.equal(store.fullAudioState, 'none')

    // 打开另一会话 → 失效（合并产物属旧目录）
    store.fullAudioState = 'ready'
    store.openingId = 'm2'
    store.handleOpenResult({ t: 'meetingOpenResult', ok: true, meetingId: 'm2', dir: 'd2', phase: 'done', seconds: 5, participants: [], recordings: ['chunk-001.wav'], createdAt: 1, transcripts: [] })
    assert.equal(store.fullAudioState, 'none')

    assert.equal(FULL_RECORDING_FILE, 'recording-full.wav')
  })
})

await describe("Speaker picker", async () => {
  /** 说话人选人候选：buildSpeakerCandidates / filterSpeakerCandidates 纯函数回归
   *（转写段编辑重设计——参会人优先、按名去重、副行拼装、大小写不敏感过滤） */

  const moduleHooks = registerHooks({
    resolve(specifier, context, nextResolve) {
      if (specifier.startsWith('.') && context.parentURL) {
        const url = new URL(`${specifier}.ts`, context.parentURL)
        if (existsSync(url)) return nextResolve(url.href, context)
      }
      return nextResolve(specifier, context)
    },
  })
  after(() => moduleHooks.deregister())

  const { buildSpeakerCandidates, filterSpeakerCandidates } = await import('../src/meeting/store.ts')
  const { parseHostMessage } = await import('../src/bridge/protocol.ts')

  const FROM_TRANSCRIPT = '转写中出现'

  const participants = [
    { name: '王建国', organization: '市府办', title: '主任', contact: '' },
    { name: '李红', organization: '组织部', title: '科员', contact: '1234' },
  ]

  /** 经宿主 meetingOpenResult 真实线形注入参会人（防纯手工对象与协议形状漂移；
   * 包内其余字段按协议守卫最小合法值补齐） */
  function participantsViaProtocol(raw) {
    const msg = {
      t: 'meetingOpenResult',
      ok: true,
      meetingId: '20260912-100000',
      dir: 'C:\\x\\20260912-100000',
      phase: 'done',
      seconds: 120,
      notes: '',
      transcripts: [],
      participants: raw,
      createdAt: 1,
    }
    const parsed = parseHostMessage(msg)
    assert.ok(parsed !== null, 'meetingOpenResult 应通过协议校验')
    return parsed.participants
  }

  test('候选 = 参会人优先（副行 = 单位 · 职务），转写补充者带标记排后', () => {
    const participants = participantsViaProtocol([
      { name: '王建国', organization: '市府办', title: '主任', contact: '' },
      { name: '李红', organization: '组织部', title: '科员', contact: '1234' },
    ])
    const cands = buildSpeakerCandidates(participants, ['', '王建国', '赵六'], FROM_TRANSCRIPT)
    assert.deepEqual(cands, [
      { name: '王建国', sub: '市府办 · 主任' },
      { name: '李红', sub: '组织部 · 科员' },
      { name: '赵六', sub: FROM_TRANSCRIPT },
    ])
  })

  test('去重：转写说话人与参会人同名只保留参会人条目；空名与空白名跳过', () => {
    const participants = participantsViaProtocol([
      { name: '王建国', organization: '', title: '', contact: '' },
      { name: '  ', organization: 'x', title: '', contact: '' },
    ])
    const cands = buildSpeakerCandidates(participants, ['王建国', ''], FROM_TRANSCRIPT)
    assert.deepEqual(cands, [{ name: '王建国', sub: '' }])
  })

  test('过滤：大小写不敏感子串匹配；空白查询 = 全量', () => {
    const cands = [
      { name: 'Wang', sub: 'a' },
      { name: '李红', sub: 'b' },
    ]
    assert.deepEqual(filterSpeakerCandidates(cands, ' wang '), [cands[0]])
    assert.deepEqual(filterSpeakerCandidates(cands, '  '), cands)
    assert.deepEqual(filterSpeakerCandidates(cands, '红'), [cands[1]])
    assert.deepEqual(filterSpeakerCandidates(cands, '不存在'), [])
  })
})

await describe("Responsive layout", () => {
  /**
   * 会议 UI 响应式重设计回归测试（2026-09-12 设计规格 §5.1）。
   * 方法论：视觉布局问题翻译为源码级几何断言（零依赖 node:test）——
   * 横向滚动条根因（H1-H8）与弹窗顶部锚定规范的关键 CSS 规则必须存在，
   * 防止后续改动回退出横滚/弹窗居中问题。
   */

  const root = join(dirname(fileURLToPath(import.meta.url)), '..', 'src')
  // 归一化排版空白：断言锁「声明形状」（display:flex / flex:1 1 220px），
  // 不该因为源码写成多行缩进而误判。
  const read = (p) =>
    readFileSync(join(root, p), 'utf8')
      .replace(/:\s+/g, ':')
      .replace(/\s*\{\s*/g, '{')
      .replace(/\s*\}/g, '}')

  const styles = read('styles.css')
  const meetingMode = read('components/MeetingMode.vue')
  const meetingHome = read('components/MeetingHome.vue')
  const transcriptStream = read('meeting/TranscriptStream.vue')
  const createDialog = read('components/MeetingCreateDialog.vue')
  const addDialog = read('components/ParticipantAddDialog.vue')
  const managerDialog = read('components/ParticipantManagerDialog.vue')

  test('dialog token: --dialog-top anchored overlay spec exists', () => {
    assert.match(styles, /--dialog-top:\s*clamp\(40px,\s*14vh,\s*200px\)/)
  })

  test('all modal overlays anchor top (not vertical center)', () => {
    // modal-overlay（设置/关于/运行/别名共用）+ msgbox-overlay：flex-start + padding-top
    const overlayBlock = styles.match(/\.modal-overlay\s*\{[^}]+\}/)?.[0] ?? ''
    assert.match(overlayBlock, /align-items:\s*flex-start/, 'modal-overlay 须顶部锚定')
    assert.match(overlayBlock, /padding-top:\s*var\(--dialog-top\)/)
    // modal max-height 与锚定联动（矮窗口不出屏）
    const modalBlock = styles.match(/\.modal\s*\{[^}]+\}/)?.[0] ?? ''
    assert.match(modalBlock, /max-height:\s*calc\(100vh - var\(--dialog-top\) - 20px\)/)
    const msgboxBlock = styles.match(/\.msgbox-overlay\s*\{[^}]+\}/)?.[0] ?? ''
    assert.match(msgboxBlock, /align-items:\s*flex-start/)
    assert.match(msgboxBlock, /padding-top:\s*var\(--dialog-top\)/)
    // 会议新建弹窗：flex 顶部锚定（V 线不支持 place-items 居中）
    const maskBlock = createDialog.match(/\.mcd-mask\{[^}]+\}/)?.[0] ?? ''
    assert.match(maskBlock, /display:flex/)
    assert.match(maskBlock, /align-items:\s*flex-start/)
    assert.match(maskBlock, /justify-content:\s*center/)
    assert.match(maskBlock, /padding-top:\s*var\(--dialog-top\)/)
  })

  test('H1: participant profile row flex-wraps instead of fixed columns', () => {
    const block = meetingMode.match(/\.mm-profile\s*\{[^}]+\}/)?.[0] ?? ''
    assert.match(block, /display:flex/, '参会人资料行须弹性换行布局')
    assert.match(block, /flex-wrap:wrap/)
    assert.doesNotMatch(block, /grid-template-columns/, '禁网格列模板（V 线丢弃该声明）')
    const input = meetingMode.match(/\.mm-profile \.mm-input\s*\{[^}]+\}/)?.[0] ?? ''
    assert.match(input, /flex:1 1 150px/, '资料输入框须可收缩到窄窗单列')
  })

  test('H2/H3: meeting home rows wrap and list never scrolls horizontally', () => {
    const head = meetingHome.match(/\.mh-head\{[^}]+\}/)?.[0] ?? ''
    assert.match(head, /flex-wrap:wrap/)
    const row = meetingHome.match(/\.mh-row\{[^}]+\}/)?.[0] ?? ''
    assert.match(row, /flex-wrap:wrap/)
    assert.match(row, /min-width:0/)
    const list = meetingHome.match(/\.mh-list\{[^}]+\}/)?.[0] ?? ''
    assert.match(list, /overflow-x:hidden/, '列表禁横滚（内容行自身自适应）')
    const snippet = meetingHome.match(/\.mh-snippet\{[^}]+\}/)?.[0] ?? ''
    assert.match(snippet, /min-width:0/, '摘要须可收缩（去固定 280px）')
    assert.doesNotMatch(snippet, /max-width:280px/)
    const name = meetingHome.match(/\.mh-name\{[^}]+\}/)?.[0] ?? ''
    assert.match(name, /max-width:100%/, '会议名不超行宽（去固定 320px）')
    assert.doesNotMatch(name, /max-width:320px/)
  })

  test('H4: home search input grows and shrinks', () => {
    const input = meetingHome.match(/\.mh-search-input\{[^}]+\}/)?.[0] ?? ''
    assert.match(input, /flex:1 1 220px/)
    assert.match(input, /min-width:0/)
  })

  test('H5: create dialog chips wrap; participant inputs use AppInput with definite flex basis', () => {
    // 2026-09-13 重设计：内联资料行迁入 ParticipantAddDialog，新建弹窗只留 chips
    // 2026-10-23 重排 + AppInput 统一组件：布局由 wrapper（.app-input.ai-grow）扛，
    // 内层 input 只管文字。不变量两代同源：① 行内可换行/可收缩不横滚；
    // ② 可打字 input 必须带确定 flex-basis——flex:1 1 0 曾把文字测量打没
    //（占位符消失、单位/职务/联系方式无法输入），用户实测红样 2026-10-23。
    const chips = createDialog.match(/\.mcd-chips\{[^}]+\}/)?.[0] ?? ''
    assert.match(chips, /flex-wrap:wrap/, '已选参会人 chips 须换行布局')
    assert.doesNotMatch(addDialog, /repeat\(4/)
    assert.match(addDialog, /<AppInput/, '参会人弹窗输入框须走统一 AppInput 组件')
    for (const row of [...addDialog.match(/\.pad-new-row\{[^}]+\}/g) ?? [], ...managerDialog.match(/\.pmd-new-row\{[^}]+\}/g) ?? []]) {
      assert.match(row, /flex-wrap:wrap/, '表单行须可换行（窄窗横滚根因锁）')
    }
    const grow = styles.match(/\.app-input\.ai-grow\{[^}]+\}/)?.[0] ?? ''
    assert.match(grow, /flex:1 1 120px/, 'AppInput 弹性行内须带确定 basis（V 线文字测量法则）')
    assert.match(grow, /min-width:0/)
  })

  test('H6: transcript meta row wraps; edit speaker input shrinks', () => {
    const meta = transcriptStream.match(/\.ts-meta\s*\{[^}]+\}/)?.[0] ?? ''
    assert.match(meta, /flex-wrap:\s*wrap/)
    const speaker = transcriptStream.match(/\.ts-edit-speaker\s*\{[^}]+\}/)?.[0] ?? ''
    // a698195 修复：flex-basis 在纵向容器作用高度 → 弹性收缩（flex:1 + min-width:0）
    assert.match(speaker, /flex:\s*1/)
    assert.match(speaker, /min-width:\s*0/)
    assert.doesNotMatch(speaker, /(^|[^-])width:\s*180px/, '固定宽须改弹性收缩')
  })

  test('H7: participant history menu clamps to viewport', () => {
    const menu = meetingMode.match(/\.mm-history-menu\s*\{[^}]+\}/)?.[0] ?? ''
    assert.match(menu, /width:\s*min\(320px,\s*80vw\)/)
  })

  test('H8: meeting mode layer clips overflow; split panes shrink without page scroll', () => {
    const layer = meetingMode.match(/\.meeting-mode\s*\{[^}]+\}/)?.[0] ?? ''
    assert.match(layer, /overflow:\s*hidden/, '工作台整层兜底禁页面级横滚')
    const body = meetingMode.match(/\.mm-body\s*\{[^}]+\}/)?.[0] ?? ''
    assert.match(body, /display:\s*flex/)
    const notes = meetingMode.match(/\.mm-notes\s*\{[^}]+\}/)?.[0] ?? ''
    const transcript = meetingMode.match(/\.mm-transcript\s*\{[^}]+\}/)?.[0] ?? ''
    assert.match(notes, /min-width:\s*0/, '左栏须可收缩')
    assert.match(transcript, /min-width:\s*0/, '右栏须可收缩')
  })

  test('meeting surfaces avoid CSS the native renderer drops', () => {
    // V 线丢弃 @media / @keyframes / grid-template-columns / 伪元素 —— 会议面曾因此「变形」
    for (const [name, src] of [
      ['MeetingHome', meetingHome],
      ['MeetingMode', meetingMode],
      ['MeetingCreateDialog', createDialog],
      ['ParticipantAddDialog', addDialog],
    ]) {
      assert.ok(!/@media/.test(src), `${name} 不得依赖 @media（宿主不消费）`)
      assert.ok(!/@keyframes/.test(src), `${name} 不得依赖 @keyframes（宿主不消费）`)
      assert.ok(!/grid-template-columns/.test(src), `${name} 不得依赖网格列模板`)
    }
    // 设置弹窗导航列：grid 模板列会被丢弃 → 必须改成固定宽 + flex 主列
    const settings = read('meeting/MeetingSettingsDialog.vue')
    assert.ok(!/grid-template-columns/.test(settings))
    const settingsBody = settings.match(/\.ms-body\{[^}]+\}/)?.[0] ?? ''
    assert.match(settingsBody, /display:flex/)
  })

  test('controls cluster into semantic groups with group gap token', () => {
    assert.match(styles, /--mm-group-gap:\s*18px/)
    const controls = meetingMode.match(/\.mm-controls\s*\{[^}]+\}/)?.[0] ?? ''
    assert.match(controls, /var\(--mm-group-gap\)/)
    const group = meetingMode.match(/\.mm-group\s*\{[^}]+\}/)?.[0] ?? ''
    assert.match(group, /inline-flex/, '控制按钮须聚簇成组')
  })

  test('phase timer capsule replaces bare phase text + flex spacer', () => {
    const capsule = meetingMode.match(/\.mm-capsule\s*\{[^}]+\}/)?.[0] ?? ''
    assert.match(capsule, /border-radius:\s*999px/, '相位计时聚合为胶囊')
    assert.match(capsule, /flex-shrink:\s*0/, '胶囊不可压缩（压缩会换行错乱）')
    assert.ok(!meetingMode.includes('mm-flex'), '占位 span 已移除（胶囊锚定右缘）')
  })
})
