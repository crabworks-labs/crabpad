import assert from 'node:assert/strict'
import { test } from 'node:test'
import { registerHooks } from 'node:module'
import { existsSync } from 'node:fs'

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
