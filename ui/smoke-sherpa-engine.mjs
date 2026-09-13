/** 冒烟：本地 ASR 双引擎切换（sherpa-onnx SenseVoice 按片 CLI，M-A）
 * 断言：设置切 sherpa 广播生效 / localEngine.kind=bundled 对账 / 进入会议模式
 * 无常驻进程（diag 留痕）/ 录音切片经 CLI 转写 transcript 事件 ok=true /
 * 结束会议 done / 切回 whisper 引擎对账恢复。
 * 用法：node smoke-sherpa-engine.mjs <wsUrl> [sandboxDataDir]；
 * 需便携沙箱（Data\portable.marker）+ assets\asr\sherpa 引擎与模型就位。 */
import WebSocket from 'ws'
import fs from 'node:fs'
import { execSync, spawn } from 'node:child_process'

const wsUrl = process.argv[2]
const DATA_DIR = process.argv[3] ?? '../target/smoke-sherpa/Data'
if (!wsUrl) { console.error('usage: node smoke-sherpa-engine.mjs <wsUrl> [sandboxDataDir]'); process.exit(2) }

const ws = new WebSocket(wsUrl, { maxPayload: 64 * 1024 * 1024 })
await new Promise((res, rej) => { ws.on('open', res); ws.on('error', rej) })

let seqId = 0
const pending = new Map()
ws.on('message', (raw) => {
  const msg = JSON.parse(raw)
  if (msg.id && pending.has(msg.id)) { pending.get(msg.id)(msg); pending.delete(msg.id) }
})
function send(method, params = {}) {
  const id = ++seqId
  return new Promise((res) => { pending.set(id, res); ws.send(JSON.stringify({ id, method, params })) })
}
async function evaljs(expr) {
  const r = await send('Runtime.evaluate', { expression: expr, returnByValue: true, awaitPromise: true })
  if (r.result?.exceptionDetails) throw new Error('eval fail: ' + JSON.stringify(r.result.exceptionDetails.exception?.description ?? r.result.exceptionDetails))
  return r.result?.result?.value
}
const sleep = (ms) => new Promise((r) => setTimeout(r, ms))

async function waitFor(expr, timeout = 8000, label = expr) {
  const t0 = Date.now()
  while (Date.now() - t0 < timeout) {
    if (await evaljs(expr)) return true
    await sleep(200)
  }
  throw new Error('waitFor timeout: ' + label)
}

let passed = 0
function ok(cond, label) {
  if (!cond) throw new Error('ASSERT FAIL: ' + label)
  passed += 1
  console.log('  ok', passed, '-', label)
}

function hasWhisperServer() {
  try {
    const out = execSync('tasklist /FI "IMAGENAME eq whisper-server.exe" /NH', { encoding: 'utf8' })
    return out.toLowerCase().includes('whisper-server.exe')
  } catch { return false }
}

/* ---- 前置：pinia 桥 + 引擎资产在位 ---- */
await waitFor(`!!document.body`, 8000, 'app ready')
await evaljs(`(async () => {
  const app = document.querySelector('#app')?.__vue_app__ ?? document.body.firstElementChild?.__vue_app__
  if (!app) return false
  const pinia = app.config.globalProperties.$pinia
  window.__pinia = pinia
  window.__ui = pinia._s.get('ui')
  window.__m = pinia._s.get('meeting')
  window.__cfg = pinia._s.get('meetingConfig')
  return true
})()`)
await waitFor(`window.__ui && window.__m && window.__cfg`, 6000, 'pinia store bridge')
ok(fs.existsSync('../assets/asr/sherpa/sherpa-onnx-offline.exe'), 'assets\\asr\\sherpa 引擎与模型在位（仓库回退候选）')

/* ---- 1. 设置切 sherpa：保存即生效（广播对账） ---- */
await evaljs(`(async () => {
  // 云端未配置（asrUrl 空）= 本地引擎自动激活语义；引擎切 sherpa
  window.__cfg.update({ asrUrl: '', local: { ...window.__cfg.settings.local, engine: 'sherpa', enabled: true } })
  return true
})()`)
await waitFor(`window.__cfg.settings.local.engine === 'sherpa'`, 6000, 'engine=broadcast applied')
ok(true, '设置切换 sherpa 经 meetingSettingsSet 广播生效')

/* ---- 2. 状态对账：kind=sherpa + bundled=true ---- */
await evaljs(`window.__m.pollStatus()`)
await waitFor(`window.__m.localEngine?.kind === 'sherpa' && window.__m.localEngine?.bundled === true`, 8000, 'localEngine kind/bundled')
ok(true, 'meetingStatusResult.localEngine：kind=sherpa bundled=true（宿主按 kind 探测 asr\\sherpa）')

/* ---- 3. 进入会议模式：sherpa 无常驻子进程（diag 留痕） ---- */
await evaljs(`window.__ui.openMeetingMode() || true`)
await waitFor(`!!document.querySelector('.meeting-home')`, 8000, 'meeting home visible')
ok(!hasWhisperServer(), '无 whisper-server 常驻子进程（按片调 CLI 语义）')

/* ---- 4. 新建会议 + 开麦：切片经 sherpa CLI 转写 ---- */
await evaljs(`(async () => {
  window.__m.openCreateDialog()
  window.__m.title = '冒烟双引擎'
  window.__m.createDraft(true)
  return true
})()`)
await waitFor(`window.__m.phase === 'recording'`, 10000, 'draft started (recording)')
await evaljs(`window.__m.toggleRecord()`)
await waitFor(`window.__m.recordOn === true`, 8000, 'record on')
console.log('  ..录音中（扬声器循环播放 TTS 供麦克风拾音，等待切片 + CLI 转写）')
// 音频源：静音房间里纯静音不成片（M5 切片器语义），用系统喇叭循环播放
// 中文 TTS 语音（约 9s/遍 × 12 遍 ≈ 110s）供麦克风拾音
const ttsWav = process.argv[4] ?? '../assets/asr/_tts-smoke.wav'
let player = null
if (fs.existsSync(ttsWav)) {
  player = spawn('powershell', ['-NoProfile', '-Command',
    `$p = New-Object Media.SoundPlayer ${JSON.stringify(fs.realpathSync(ttsWav))}; ` +
    `1..12 | ForEach-Object { $p.PlaySync() }`], { stdio: 'ignore', detached: true })
  player.unref()
}
/* 环境前置：麦克风必须真的有电平（静音/断开时切片器纯静音不成片，这是 M5
 * 语义不是缺陷）。30s 内 level 恒 0 → 明确跳过，不假装通过 */
let micLive = false
{
  const t0 = Date.now()
  while (Date.now() - t0 < 30000) {
    if (await evaljs(`(window.__m.level ?? 0) > 0.001`)) { micLive = true; break }
    await sleep(300)
  }
}
if (!micLive) {
  console.log('\nSKIP: 麦克风无输入电平（静音/断开）——宿主转写链路已单独验证，请开麦后重跑本脚本')
  process.exit(0)
}
ok(true, '麦克风有输入电平（拾音链路活）')
// 首切片 ≤35s 到达 + CLI 加载模型 1~2s + 推理 + 重试余量；须为已确认段
//（ok=true + 有 seq + 非占位——chunkDone 占位段 ok 默认值会骗过弱断言）
await waitFor(`(window.__m.transcripts ?? []).some(t => t.ok === true && typeof t.seq === 'number' && !t.pending && t.text !== '')`, 180000, 'first transcript ok')
if (player?.pid) { try { execSync(`taskkill /F /PID ${player.pid}`, { stdio: 'ignore' }) } catch {} }
const seg = await evaljs(`(window.__m.transcripts ?? []).find(t => t.ok === true && typeof t.seq === 'number' && !t.pending) ?? null`)
ok(seg !== null, `切片经 sherpa 转写 ok=true（seq=${seg.seq} text=${JSON.stringify((seg.text ?? '').slice(0, 30))}）`)
ok(!hasWhisperServer(), '转写全程无 whisper-server 进程（引擎选择生效）')

/* ---- 5. 结束会议（Stop = 关麦 + 切片排空 → done；仅关麦不收尾） ---- */
await evaljs(`window.__m.stopMeeting()`)
await waitFor(`window.__m.phase === 'done'`, 90000, 'meeting done after queue drain')
ok(true, '结束会议 → 队列排空 → phase=done')

/* ---- 6. 退出模式 + 切回 whisper：状态对账恢复 ---- */
await evaljs(`window.__m.closeMode()`)
await sleep(500)
await evaljs(`(async () => {
  window.__cfg.update({ local: { ...window.__cfg.settings.local, engine: 'whisper' } })
  return true
})()`)
await waitFor(`window.__cfg.settings.local.engine === 'whisper'`, 6000, 'engine back to whisper')
await evaljs(`window.__m.pollStatus()`)
await waitFor(`window.__m.localEngine?.kind === 'whisper'`, 8000, 'localEngine kind=whisper')
ok(true, '切回 whisper 引擎：localEngine.kind 对账恢复')

console.log(`\n${passed} 断言全绿`)
process.exit(0)
