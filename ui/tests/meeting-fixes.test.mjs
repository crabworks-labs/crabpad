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
