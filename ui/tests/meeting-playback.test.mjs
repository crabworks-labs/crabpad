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
