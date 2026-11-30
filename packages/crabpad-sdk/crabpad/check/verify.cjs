// One automatic verification entry point. Visual screenshots are deliberately
// left to manual screenshot acceptance; they are not counted as automatic tests.
//
//   node packages/crabpad-sdk/crabpad/check/verify.cjs
//
// Every gate records raw output and contributes to the application release deadline.
// The Node test gate additionally verifies same-run per-file receipts and TAP.
// All test/build temporary files are rooted under the selected target/tmp.
const { spawnSync } = require('child_process')
const fs = require('fs')
const path = require('path')
const { discoverRepositoryTests } = require('./test.cjs')
const { resolveVerificationBuildPaths } = require('../lib/build-paths.cjs')
const { terminateTree } = require('../../build/process-budget.cjs')
const { MAX_RUN_MS } = require('../../cli/build-crabpad.cjs')
const { tailLines, gateNodeTests: checkTestReceipts } = require('../../testing/node-test-gate.cjs')

const REPO = path.resolve(__dirname, '../../../..')
const { target: TARGET } = resolveVerificationBuildPaths(REPO)
const EXE = path.join(TARGET, 'release', 'crabpad.exe')
const TOOLS_EXE = path.join(TARGET, 'release', 'crabpad-tools.exe')
const VUE_TSC = path.join(REPO, 'ui', 'node_modules', 'vue-tsc', 'bin', 'vue-tsc.js')
const VERIFY_DIR = path.join(TARGET, 'verify')
// `verdict.txt` 用于本轮结论；每次运行前清空，避免陈旧日志混轮。
const LOG_DIR = path.join(VERIFY_DIR, 'logs')
const VERDICT = path.join(VERIFY_DIR, 'verdict.txt')
const NODE_JOURNAL = path.join(VERIFY_DIR, 'node-test-files.jsonl')
const TMP = path.join(TARGET, 'tmp')

const ENV = { ...process.env, CARGO_TARGET_DIR: TARGET, CRABPAD_TEST_TMP: TMP, TEMP: TMP, TMP }
fs.mkdirSync(TMP, { recursive: true })
for (const key of Object.keys(ENV)) {
  if (key.toUpperCase() === 'CRABPAD_NODE_TEST_JOURNAL') delete ENV[key]
}

let runStartedAt = null
const requestedRunLimit = Number(process.env.CRABPAD_VERIFY_TIMEOUT_MS || MAX_RUN_MS)
const RUN_LIMIT_MS = Number.isSafeInteger(requestedRunLimit) && requestedRunLimit > 0
  ? Math.min(requestedRunLimit, MAX_RUN_MS)
  : MAX_RUN_MS
function remainingMs() { return runStartedAt == null ? RUN_LIMIT_MS : Math.max(0, RUN_LIMIT_MS - (Date.now() - runStartedAt)) }
function exec(file, args, env = ENV, timeout = remainingMs()) {
  const t0 = Date.now()
  if (timeout <= 0) return { stdout: '', out: '', pid: null, status: null, error: Error('verification deadline reached'), secs: 0, timedOut: true }
  const r = spawnSync(file, args, {
    cwd: REPO, env, encoding: 'utf8', maxBuffer: 64 * 1024 * 1024,
    timeout, windowsHide: true,
  })
  const timedOut = r.error?.code === 'ETIMEDOUT'
  if (timedOut) terminateTree(r.pid, 5000)
  return {
    stdout: r.stdout ?? '', out: `${r.stdout ?? ''}${r.stderr ?? ''}`, pid: r.pid,
    status: timedOut ? null : r.status, error: r.error, timedOut,
    secs: (Date.now() - t0) / 1000,
  }
}
// —— 闸门定义：gate(out, res) -> { ok, detail, badLines } ——
// detail 无条件打印（退出码、回执计数等真值），失败时另附输出尾部——
// 闸门输出必须能自己回答「哪条判据、什么真值」。

const exitOnly = (out, res) => {
  const ok = res.status === 0 && !res.error
  return { ok, detail: `exit=${res.status}`, badLines: ok ? [] : tailLines(out) }
}

function execNodeTests(step) {
  let expected
  try {
    expected = discoverRepositoryTests('app')
  } catch (error) {
    return { expected: [], discoveryError: error, error, out: '', stdout: '', status: null, secs: 0 }
  }
  const override = Object.keys(ENV).find(k => /^(?:NODE_OPTIONS|NODE_TEST_CONTEXT)$/i.test(k) && ENV[k]?.trim())
  if (override) {
    const error = Error(`正式 Node 自测拒绝继承 ${override}`)
    return { expected, discoveryError: error, error, out: '', stdout: '', status: null, secs: 0 }
  }
  const remaining = remainingMs()
  const margin = Math.min(2000, Math.floor(remaining / 20))
  const result = exec(step.file, step.args, {
    ...ENV,
    CRABPAD_NODE_TEST_JOURNAL: NODE_JOURNAL,
    CRABPAD_TEST_TIMEOUT_MS: String(Math.max(1, remaining - margin)),
  }, remaining)
  const marker = /crabpad-test-run pid=(\d+)/.exec(result.out)
  result.testPid = marker ? Number(marker[1]) : null
  return { ...result, expected }
}
function gateNodeTests(out, res, journal = NODE_JOURNAL) {
  return checkTestReceipts(out, res, journal)
}
const TOOL = (name, file, args, gate = exitOnly, needsToolsExe = false) => ({ name, file, args, gate, needsToolsExe })

const steps = [
  TOOL('check-bridge 桥通道', TOOLS_EXE, ['check-bridge'], exitOnly, true),
  TOOL('check-app 整壳装载', TOOLS_EXE, ['check-app'], exitOnly, true),
  TOOL('check-chrome 组件面', TOOLS_EXE, ['check-chrome'], exitOnly, true),
  TOOL('check-kernel 内核通道', TOOLS_EXE, ['check-kernel'], exitOnly, true),
  TOOL('check-stores store 装载', TOOLS_EXE, ['check-stores'], exitOnly, true),
  TOOL('coverage-bridge 命令面', TOOLS_EXE, ['coverage-bridge'], exitOnly, true),
  TOOL('coverage-reach 分母对账', TOOLS_EXE, ['coverage-reach'], exitOnly, true),
  TOOL('check-ledger-complete 台账', TOOLS_EXE, ['ledger-complete'], exitOnly, true),
  TOOL('coverage-sheet 样式覆盖', TOOLS_EXE, ['coverage-sheet'], exitOnly, true),
  TOOL('check-asr 语音链路', TOOLS_EXE, ['check-asr'], exitOnly, true),
  TOOL('check-asr 中文内容', TOOLS_EXE, [
    'check-asr', '--wav', path.join(REPO, 'assets', 'asr', 'fixtures', 'zh-verify-16k.wav'),
    '--lang', 'zh', '--expect', '乡村振兴',
  ], exitOnly, true),
  TOOL('check-coverage-tools 口径锁', 'python', [path.join(REPO, 'packages', 'crabpad-sdk', 'crabpad', 'tools', 'check', 'check-coverage-tools.py')]),
  TOOL('UI TypeScript check', process.execPath, [VUE_TSC, '--noEmit', '--project', path.join(REPO, 'ui', 'tsconfig.json')]),
  TOOL('Node tests (2 workers)', process.execPath, [path.join(REPO, 'packages', 'crabpad-sdk', 'crabpad', 'check', 'test.cjs'), 'app'], gateNodeTests),
]

const haveExe = fs.existsSync(EXE)
const haveToolsExe = fs.existsSync(TOOLS_EXE)
if (require.main === module && !haveExe) console.log(`verify: 缺 release 二进制 ${EXE}（先跑 npm run release）`)
if (require.main === module && !haveToolsExe) console.log(`verify: 缺工具壳 ${TOOLS_EXE}（先运行 npm run sdk:build，再运行 npm run release）`)

function runAll() {
  runStartedAt = Date.now()
  for (const dir of [VERIFY_DIR, LOG_DIR, TMP]) fs.mkdirSync(dir, { recursive: true })
  fs.rmSync(VERDICT, { force: true })
  fs.rmSync(NODE_JOURNAL, { force: true })
  for (const f of fs.readdirSync(LOG_DIR)) if (f.endsWith('.txt')) fs.rmSync(path.join(LOG_DIR, f), { force: true })
  const results = [], log = []
  let stopReason = null
  let stopCode = null
  log.push(`verify: repo=${REPO} exe=${haveExe ? '有' : '缺'} tools_exe=${haveToolsExe ? '有' : '缺'}`)
  for (const [i, step] of steps.entries()) {
    let res
    if (!stopReason && remainingMs() <= 3000) {
      stopReason = 'overall deadline reached; remaining gates were not run'
      stopCode = 124
    }
    if (stopReason) {
      res = { out: '', status: null, error: Error(`not run: ${stopReason}`), secs: 0 }
    } else {
      const missing = (step.needsExe && !haveExe) || (step.needsToolsExe && !haveToolsExe)
      if (missing) {
        const gone = step.needsToolsExe && !haveToolsExe ? TOOLS_EXE : EXE
        res = { out: '', status: null, error: new Error(`缺二进制 ${gone}`), secs: 0 }
      } else if (step.gate === gateNodeTests) {
        res = execNodeTests(step)
      } else {
        res = exec(step.file, step.args)
      }
    }
    if (res.timedOut || res.status === 124) {
      stopReason = 'overall deadline reached; remaining gates were not run'
      stopCode = 124
    }
    if (res.status === 125) {
      stopReason = 'memory safety reserve reached; remaining gates were not run'
      stopCode = 125
    }
    const g = step.gate(res.out, res)
    results.push({ name: step.name, ...g, secs: res.secs })
    fs.writeFileSync(path.join(LOG_DIR, `${i + 1}-${slug(step.name)}.txt`), res.out)
    log.push(`${g.ok ? 'PASS' : 'FAIL'}  ${step.name}  ${g.detail}  ${res.secs.toFixed(1)}s${res.error ? ` — ${res.error.message}` : ''}`)
    if (!g.ok) for (const line of g.badLines || []) log.push(`     | ${line}`)
    console.log(`verify: ${g.ok ? 'PASS' : 'FAIL'}  ${pad(step.name)} ${g.detail}${res.error ? ` — ${res.error.message}` : ''}`)
    if (!g.ok) for (const line of g.badLines || []) console.log(`         | ${line}`)
  }
  const failed = results.filter(r => !r.ok)
  const elapsed = (Date.now() - runStartedAt) / 1000
  log.push('人工验收：app-full 画面 / V 线交互与图像 / UI 组件场景由人工确认，不计为自动通过；Node 离屏功能用例不替代产品视觉验收。')
  log.push(`耗时: ${elapsed.toFixed(1)}s / 上限 ${Math.round(RUN_LIMIT_MS / 60000)}min`)
  log.push(`总计: ${results.length} 项 / 通过 ${results.length - failed.length} / 失败 ${failed.length}`)
  log.push(`留底: logs/ 共 ${results.length} 个文件（raw stdout+stderr 未截断）`)
  fs.writeFileSync(VERDICT, log.join('\n') + '\n')
  console.log('')
  console.log('verify: 人工验收待做（app-full 画面 / V 线交互由人工确认）')
  console.log(`verify: elapsed=${elapsed.toFixed(1)}s limit=${Math.round(RUN_LIMIT_MS / 60000)}min`)
  console.log(`verify: ${results.length} 项 / 通过 ${results.length - failed.length} / 失败 ${failed.length}` +
    (failed.length ? ` —— ${failed.map(f => f.name).join('、')}` : ''))
  console.log(`verify: 结论表 ${VERDICT}`)
  process.exit(stopCode ?? (failed.length ? 1 : 0))
}

function pad(name) {
  // 中文按两格宽估算，让 detail 列大致对齐（纯观感，不参与判据）
  let w = 0
  for (const ch of name) w += ch.charCodeAt(0) > 0x2E80 ? 2 : 1
  return name + ' '.repeat(Math.max(1, 30 - w))
}

// 日志文件名：闸门名里只有空格与 Windows 非法字符需要替换，中文保留（一眼能对上
// 「哪一档的原始输出」）。
function slug(name) {
  return name.replace(/\s+/g, '-').replace(/[\\/:*?"<>|]/g, '_')
}

// 闸门自身可被 packages/crabpad-sdk/tests/build/verify-gates.test.cjs 直接喂日志断言（判据必须有区分力）。
module.exports = { exitOnly, gateNodeTests, steps, slug, RUN_LIMIT_MS }

if (require.main === module) runAll()
