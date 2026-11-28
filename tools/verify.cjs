// 一条命令跑完过去靠记忆维护的闸门表（AGENTS「已验证基线」那串）。
//
//   node tools/verify.cjs
//
// 为什么需要它：基线是 5 条装载预检 + 4 条覆盖率/台账闸门 + 1 个 Python 口径锁
// + 工具自测 + 三套截图回归 + ASR 链路探针，十五个入口各有自己的调用姿势。
// 漏跑一个、或把「退出码 0」当成「这轮为真」，
// 都是「说不清的红」的另一种形态。
//
// 判据分层（这是本文件唯一不显然的地方）：
//   · Rust 工具壳（含装载预检五档）/Python 口径锁：退出码就是结论。
//     Node 自测还要求本次子进程的逐文件回执覆盖两个 glob；回执永远不能覆盖非零退出码。
//     2026-10-23 起四条覆盖率/台账闸门由 `python tools/*.py` 改为
//     `target/release/crabpad-tools.exe <子命令>`（缺壳 = 该条记 FAIL，不静默绿）；
//     同日 `check-{bridge,app,chrome,kernel,stores}.cjs` 也改成同一壳的 `check-<面>`
//     子命令——预检从 Node V8 搬进产品真正跑的 QuickJS，`check-ui.cjs` 随之删除
//     （四条场景判据已被 `--shot-ui` 场景表逐条覆盖且更强，见第十五批 D）。
//   · `--shot-ui`       失败时 `std::process::exit(1)`——退出码可信。
//   · `--shot-app-full` 打完终态行后走 `el.exit()`，**失败也退 0**。
//   · `--shot-vline`    在 join 回来的线程里跑完 `return`，**失败也退 0**。
//   ⇒ 两套档的结论只在 stdout 的 verdict 行里，所以这里按「退出码 0 且 verdict 为真」
//     双闸收口。只改 Rust 退出码并不解决「打印与判据分家」，口径写在闸门这一边。
//
// TEMP/TMP 指向所选 target/tmp；验收原始输出在 target/verify 归档后仍按规则写入 .tmp/test-evidence。
// 新构建的 exe 在沙箱里对 `%LOCALAPPDATA%` 无写权限，出图与测试链路会 PermissionDenied。

const { spawnSync } = require('child_process')
const fs = require('fs')
const path = require('path')

const REPO = path.resolve(__dirname, '..')
const TARGET = path.resolve(REPO, process.env.CARGO_TARGET_DIR || 'target')
const EXE = path.join(TARGET, 'release', 'crabpad.exe')
const TOOLS_EXE = path.join(TARGET, 'release', 'crabpad-tools.exe')
const SHOT_DIR = path.join(TARGET, 'verify')
// 第十五批 E：每步原始输出留底 + 一张结论表。`crabpad-tools archive-evidence <批次>`
// 以 `verdict.txt` 在场为前置条件（缺 = 没跑过闸门，不许拿一堆陈旧截图当证据）。
const LOG_DIR = path.join(SHOT_DIR, 'logs')
const VERDICT = path.join(SHOT_DIR, 'verdict.txt')
const NODE_JOURNAL = path.join(SHOT_DIR, 'node-test-files.jsonl')
const NODE_GLOBS = ['tools/tests/*.test.cjs', 'backend/tools/tests/*.test.cjs']
const TMP = path.join(TARGET, 'tmp')

const ENV = { ...process.env, CARGO_TARGET_DIR: TARGET, CRABPAD_TEST_TMP: TMP, TEMP: TMP, TMP }
fs.mkdirSync(TMP, { recursive: true })
for (const key of Object.keys(ENV)) {
  if (key.toUpperCase() === 'CRABPAD_NODE_TEST_JOURNAL') delete ENV[key]
}

function exec(file, args, env = ENV) {
  const t0 = Date.now()
  const r = spawnSync(file, args, {
    cwd: REPO,
    env,
    encoding: 'utf8',
    maxBuffer: 64 * 1024 * 1024,
  })
  return {
    stdout: r.stdout ?? '',
    out: `${r.stdout ?? ''}${r.stderr ?? ''}`,
    pid: r.pid,
    status: r.status,
    error: r.error,
    secs: (Date.now() - t0) / 1000,
  }
}

function tailLines(out, n = 12) {
  return out
    .split(/\r?\n/)
    .map((l) => l.trimEnd())
    .filter((l) => l !== '')
    .slice(-n)
}

// —— 闸门定义：gate(out, res) -> { ok, detail, badLines } ——
// detail 无条件打印（退出码、帧数这类真值），失败时另附输出尾部——
// 闸门输出必须能自己回答「哪条判据、什么真值」。

const exitOnly = (out, res) => {
  const ok = res.status === 0 && !res.error
  return { ok, detail: `exit=${res.status}`, badLines: ok ? [] : tailLines(out) }
}

// 在启动前按 Node 的 glob 语义取得本轮分母。仍将原 glob 原样交给同一个串行 runner。
function execNodeTests(step) {
  const expected = []
  let discoveryError
  try {
    for (const glob of NODE_GLOBS) {
      const matches = fs.globSync(glob, { cwd: REPO })
      if (!matches.length) throw Error(`没有测试文件匹配 ${glob}`)
      expected.push(...matches.map(f => f.split(path.sep).join('/')))
    }
  } catch (e) { discoveryError = e }
  // The runner must not inherit test selection, redirection or worker mode from its caller.
  const override = Object.keys(ENV).find(k => /^(?:NODE_OPTIONS|NODE_TEST_CONTEXT)$/i.test(k) && ENV[k]?.trim())
  if (override) {
    const error = Error(`正式 Node 自测拒绝继承 ${override}`)
    return { expected, discoveryError: error, error, out: '', stdout: '', status: null, secs: 0 }
  }
  return { ...exec(step.file, step.args, { ...ENV, CRABPAD_NODE_TEST_JOURNAL: NODE_JOURNAL }), expected, discoveryError }
}

function checkNodeTap(stdout, summary) {
  const text = stdout.replace(/\r\n/g, '\n').trimEnd()
  const footer = text.split('\n').slice(-9)
  const pattern = /^1\.\.(\d+)\n# tests (\d+)\n# suites (\d+)\n# pass (\d+)\n# fail (\d+)\n# cancelled (\d+)\n# skipped (\d+)\n# todo (\d+)\n# duration_ms \d+(?:\.\d+)?$/
  const m = pattern.exec(footer.join('\n'))
  if (!text.startsWith('TAP version 13\n') || (text.match(/^1\.\.\d+$/gm) || []).length !== 1 || !m) throw Error('stdout 缺少唯一完整 TAP 13 终态')
  for (const [i, k] of ['topLevel', 'tests', 'suites', 'passed', 'failed', 'cancelled', 'skipped', 'todo'].entries()) {
    if (Number(m[i + 1]) !== summary.counts?.[k]) throw Error(`TAP ${k}=${m[i + 1]}，Node 终态=${summary.counts?.[k]}`)
  }
}

function gateNodeTests(out, res) {
  const bad = [], pending = new Set(res.expected)
  const sums = { tests: 0, passed: 0, failed: 0, cancelled: 0, skipped: 0, todo: 0 }
  let completed = 0, active = null, terminal, run
  try {
    if (res.discoveryError) throw res.discoveryError
    // 先处理已经刷盘的完整前缀；坏的尾行翻红，但不能抹掉之前的文件进度。
    const lines = fs.readFileSync(NODE_JOURNAL, 'utf8').split('\n')
    const fragment = lines.pop()
    for (let i = 0; i < lines.length; i++) {
      let r
      try { r = JSON.parse(lines[i]) } catch { throw Error(`回执第 ${i + 1} 行 JSON 损坏`) }
      if (i === 0) {
        if (r.kind !== 'run-begin' || !Number.isInteger(res.pid) || res.pid <= 0 || r.pid !== res.pid || typeof r.run !== 'string' || !r.run) {
          throw Error(`回执进程不符：observed=${r.pid} expected=${res.pid}`)
        }
        run = r.run
      }
      if (r.version !== 1 || r.run !== run) throw Error(`回执第 ${i + 1} 行版本错误或混轮`)
      if (i === 0) continue
      if (terminal) throw Error(`终态之后还有回执：第 ${i + 1} 行`)
      if (r.kind === 'runner-summary') { terminal = r; continue }
      const f = r.file
      if (!pending.has(f)) throw Error(`非本轮或重复的文件回执：${f ?? r.kind}`)
      if (r.kind === 'file-begin' && active === null) { active = f; continue }
      if (r.kind !== 'file-end' || active !== f) throw Error(`串行文件回执顺序无效：${f} ${r.kind} active=${active}`)
      active = null; pending.delete(f); completed++
      if (r.status !== 'PASS' || !(r.counts?.tests > 0) || r.counts.failed !== 0 || r.counts.cancelled !== 0) {
        bad.push(`文件未通过：${f} status=${r.status} counts=${JSON.stringify(r.counts)}`)
      }
      if (r.counts == null) continue // 装载失败时没有用例汇总，但确实收到该文件的结束事件。
      for (const k of Object.keys(sums)) {
        if (!Number.isSafeInteger(r.counts[k]) || r.counts[k] < 0) throw Error(`文件计数无效：${f} ${k}=${r.counts[k]}`)
        sums[k] += r.counts[k]
      }
      const c = r.counts
      if (c.tests !== c.passed + c.failed + c.cancelled + c.skipped + c.todo) throw Error(`文件结果数不配平：${f} ${JSON.stringify(c)}`)
    }
    if (fragment) throw Error(`回执第 ${lines.length + 1} 行不完整`)
    if (pending.size) bad.push(`缺文件终态：${[...pending].join(', ')}`)
    if (terminal?.success !== true || !Array.isArray(terminal.openFiles) || terminal.openFiles.length) bad.push('缺少完整绿色 Node 终态')
    if (terminal) {
      checkNodeTap(res.stdout, terminal)
      // 模块装载失败时，Node 另计合成失败用例，不能当作文件实际执行的断言。
      if (terminal.success === true) for (const [k, total] of Object.entries(sums)) {
        if (terminal.counts[k] !== total) throw Error(`Node 计数不符：${k} 文件合计=${total} 终态=${terminal.counts[k]}`)
      }
    }
  } catch (e) { bad.push(`逐文件回执：${e.message}`) }
  const ok = res.status === 0 && !res.error && bad.length === 0
  if (res.status !== 0 || res.error) bad.push(...tailLines(out))
  return { ok, detail: `exit=${res.status} 文件=${completed}/${res.expected.length} 用例=${sums.tests}`, badLines: bad }
}

const gateShotAppFull = (out, res) => {
  const lines = out.split(/\r?\n/)
  const terminals = lines.filter(l => l.startsWith('shot-app: done fails='))
  const done = /^shot-app: done fails=(\d+)\b/.exec(terminals[0] || '')
  const plan = /^shot-app: done fails=\d+ plan=([a-z0-9,-]+) /.exec(terminals[0] || '')?.[1].split(',') || []
  const observed = lines.flatMap(l => /^shot-app: ([a-z0-9-]+) saved=.+ assert=PASS$/.exec(l)?.[1] || [])
  const frames = observed.length
  // 两类红都要看见：帧级 `assert=FAIL`（连带归因行），以及 single_rope /
  // picker-no-select 这类**不进帧账目**的结构级 `shot-app: xxx FAIL`。
  const bad = (out.match(/^[^\n]*(?:assert=FAIL|归因|shot-app: [\w-]+ FAIL)[^\n]*$/gm) || []).slice(-14)
  if (terminals.length !== 1 || !terminals[0].endsWith(' PASS(app-full 帧表全绿)') ||
      lines.filter(l => l.startsWith('shot-app:')).at(-1) !== terminals[0]) bad.push(`终态缺失、重复、非绿或非末行：${terminals.length} 条`)
  if (!plan.length || new Set(plan).size !== plan.length || observed.join(',') !== plan.join(',')) {
    bad.push(`帧表不匹配：实际=${observed.join(',')}；预期=${plan.join(',') || '未声明'}`)
  }
  const ok =
    !res.error && res.status === 0 && !!done && Number(done[1]) === 0 && frames > 0 && bad.length === 0
  return {
    ok,
    detail: `exit=${res.status} 帧=${frames} fails=${done ? done[1] : '无终态行'}`,
    badLines: ok ? [] : bad.length ? bad : tailLines(out),
  }
}

// --shot-vline 只有两条 verdict，逐条点名才算「都走到了」：少一行（早退/崩在半路）
// 与两行都在但内容是 FAIL，都必须是红。
const gateShotVline = (out, res) => {
  const wants = ['点击回流生效', 'img 解码像素上屏']
  const lines = (out.match(/^shot-vline: .*$/gm) || []).filter((l) => /PASS\(|FAIL\(/.test(l))
  const bad = lines.filter(l => l.includes('FAIL('))
  for (const want of wants) {
    const n = lines.filter(l => l.trimEnd().endsWith(` PASS(${want})`)).length
    if (n !== 1) bad.push(`期望恰好一次 PASS(${want})，实际 ${n} 次`)
  }
  if (lines.length !== wants.length) bad.push(`verdict 行数：实际 ${lines.length}，预期 ${wants.length}`)
  return {
    ok: !res.error && res.status === 0 && bad.length === 0,
    detail: `exit=${res.status} verdict=${lines.length}/${wants.length}`,
    badLines: bad,
  }
}

// --shot-ui 必须恰好一条终态，六个所需场景各出现一次且 failed=[] ALL PASS。
// 不能从多条（甚至互相矛盾的）终态里挑一条绿的；场景的 FAIL token（含裸 FAIL）
// 即使未进入 failed 账目，也必须独立翻红并保留原始归因行。
const gateShotUi = (out, res) => {
  const wants = ['mbox', 'banner', 'fileicon', 'about', 'naiveselect', 'scaffold']
  const lines = out.split(/\r?\n/)
  const terminals = lines.filter((line) => /^\s*shot-ui:/.test(line))
  const done = terminals.length === 1
    ? /^shot-ui: scenes=\[([^\]]*)\] failed=\[([^\]]*)\] (ALL PASS|FAIL)$/.exec(terminals[0])
    : null
  const scenes = done ? done[1].split(',') : []
  const missing = wants.filter((name) => !scenes.includes(name))
  const duplicates = scenes.filter((name, i) => scenes.indexOf(name) !== i)
  const unexpected = scenes.filter((name) => !wants.includes(name))
  const bad = lines.filter((line) => /^\s*shot-[\w-]+:/.test(line) && /\bFAIL\b/.test(line))
  if (terminals.length !== 1) {
    bad.push(`终态行数=${terminals.length}，期望恰好 1 条`)
  } else if (!done) {
    bad.push(`终态行格式无效：${terminals[0]}`)
  } else {
    if (missing.length || duplicates.length || unexpected.length) {
      bad.push(
        `场景表=[${done[1]}] 期望=[${wants.join(',')}] ` +
        `缺失=${JSON.stringify(missing)} 重复=${JSON.stringify(duplicates)} 非预期=${JSON.stringify(unexpected)}`,
      )
    }
    if (done[2] !== '' || done[3] !== 'ALL PASS') {
      bad.push(`终态 failed=[${done[2]}] verdict=${done[3]}，期望 failed=[] ALL PASS`)
    }
  }
  const all = !!done && bad.length === 0
  return {
    ok: !res.error && res.status === 0 && all,
    detail: `exit=${res.status} 终态=${terminals.length}/1 场景=${scenes.length}/${wants.length} ${all ? 'ALL PASS' : '未通过全场景终态校验'}`,
    badLines: bad.length ? bad : tailLines(out, 4),
  }
}

// CSS 布局数学/双引擎：34 case × DPI 1/1.5/2 = 102 pair。唯一完整终态与
// 逐 pair 记录一起对账；失败标记不能被绿色终态覆盖，也不能只看退出码。
const gateLayout = (out, res) => {
  const lines = out.split(/\r?\n/)
  const terminals = lines.filter((line) => /^\s*layout:\s*verdict\b/.test(line))
  const terminalTokens = (out.match(/\blayout:\s*verdict\b/g) || []).length
  const done = terminals.length === 1 && terminalTokens === 1
    ? /^layout: verdict: (PASS|FAIL) pairs=(\d+)\/(\d+) failures=(\d+)(?: output=.+)?$/.exec(terminals[0])
    : null
  const bad = lines.filter((line) => /^\s*layout(?:-json)?:/.test(line) && /\bFAIL\b/.test(line))
  if (terminals.length !== 1 || terminalTokens !== 1) {
    bad.push(`布局终态行数=${terminals.length} token=${terminalTokens}，期望恰好 1 条`)
  } else if (!done) {
    bad.push(`布局终态行格式无效：${terminals[0]}`)
  } else if (done[1] !== 'PASS' || done[2] !== '102' || done[3] !== '102' || done[4] !== '0') {
    bad.push(`布局终态 verdict=${done[1]} pairs=${done[2]}/${done[3]} failures=${done[4]}，期望 PASS pairs=102/102 failures=0`)
  }
  const pairLines = lines.filter((line) => /^\s*layout:\s*PASS\b/.test(line))
  const pairs = new Set()
  const cases = new Map()
  for (const line of pairLines) {
    const pair = /^layout: PASS case=([a-z][a-z0-9-]*) dpi=(1|1\.5|2) checks=([1-9]\d*) failures=0$/.exec(line)
    if (!pair) {
      bad.push(`布局配对行无效：${line}`)
      continue
    }
    const key = `${pair[1]}@${pair[2]}`
    if (pairs.has(key)) bad.push(`布局配对重复：${line}`)
    pairs.add(key)
    if (!cases.has(pair[1])) cases.set(pair[1], new Set())
    cases.get(pair[1]).add(pair[2])
  }
  if (pairLines.length !== 102 || pairs.size !== 102 || cases.size !== 34 || [...cases.values()].some((dpis) => dpis.size !== 3)) {
    bad.push(`布局配对记录=${pairLines.length} 唯一配对=${pairs.size} case=${cases.size}，期望 102 条 / 34 case 各含 DPI 1/1.5/2`)
  }
  if (res.status !== 0 || res.error) bad.push(`布局进程 exit=${res.status}${res.error ? ` error=${res.error.message}` : ''}，期望 exit=0 且无启动错误`)
  return {
    ok: bad.length === 0,
    detail: `exit=${res.status} 终态=${terminals.length}/1 pairs=${done ? `${done[2]}/${done[3]}` : '无有效终态'} failures=${done ? done[4] : '未知'} 配对行=${pairs.size}/102`,
    badLines: bad,
  }
}

const TOOL = (name, file, args, gate = exitOnly, needsToolsExe = false) => ({ name, file, args, gate, needsToolsExe })

const steps = [
  // 装载预检五档：与产品同一个 QuickJS、同一份装载代码，缺 bundle 由工具自己
  // 打「先跑 node tools/build-ui.cjs」的归因并以非零退出（缺件不能是静默绿）。
  TOOL('check-bridge 桥通道', TOOLS_EXE, ['check-bridge'], exitOnly, true),
  TOOL('check-app 整壳装载', TOOLS_EXE, ['check-app'], exitOnly, true),
  TOOL('check-chrome 组件面', TOOLS_EXE, ['check-chrome'], exitOnly, true),
  TOOL('check-kernel 内核通道', TOOLS_EXE, ['check-kernel'], exitOnly, true),
  TOOL('check-stores store 装载', TOOLS_EXE, ['check-stores'], exitOnly, true),
  TOOL('coverage-bridge 命令面', TOOLS_EXE, ['coverage-bridge'], exitOnly, true),
  TOOL('coverage-reach 分母对账', TOOLS_EXE, ['coverage-reach'], exitOnly, true),
  TOOL('check-ledger-complete 台账', TOOLS_EXE, ['ledger-complete'], exitOnly, true),
  TOOL('coverage-sheet 样式覆盖', TOOLS_EXE, ['coverage-sheet'], exitOnly, true),
  // ASR 行为探针（2026-10-24）：真加载 sherpa 运行库 + 真跑 VAD/解码。
  // 合成正弦只覆盖装载/布局/符号面——内容级判据要真语音，见 AGENTS「会议语音验收」。
  // 资产缺失时工具自己 exit 2（降级），闸门按非零记 FAIL：缺件不能是静默绿。
  TOOL('check-asr 语音链路', TOOLS_EXE, ['check-asr'], exitOnly, true),
  // 内容级：真中文语料必须解出中文（中文被识别成英文是用户实测缺陷，锁在这一条）。
  // 语料入库在 assets/asr/fixtures/ —— target/ 每次编译前清空，不能当固定输入。
  TOOL('check-asr 中文内容', TOOLS_EXE, [
    'check-asr',
    '--wav', path.join(REPO, 'assets', 'asr', 'fixtures', 'zh-verify-16k.wav'),
    '--lang', 'zh',
    '--expect', '乡村振兴',
  ], exitOnly, true),
  TOOL('check-coverage-tools 口径锁', 'python', [path.join('backend', 'tools', 'check-coverage-tools.py')]),
  // Native examples create GPU devices and invoke the installed process loader;
  // run every file serially instead of racing dozens of launches for the same host.
  TOOL('node --test tools/tests + backend/tools/tests', 'node',
    ['--test', '--test-concurrency=1', '--test-reporter=./tools/lib/node-file-receipts.cjs', ...NODE_GLOBS], gateNodeTests),
  // 三套截图档缺 exe 也**照记一条 FAIL**：缺件不能是静默绿。
  { ...TOOL('shot-app-full 全帧表', EXE, ['--shot-app-full', path.join(SHOT_DIR, 'app-full')], gateShotAppFull), needsExe: true },
  { ...TOOL('shot-vline V 线点击/图像', EXE, ['--shot-vline', path.join(SHOT_DIR, 'shot-vline')], gateShotVline), needsExe: true },
  { ...TOOL('shot-ui 组件场景表', EXE, ['--shot-ui', path.join(SHOT_DIR, 'shot-ui')], gateShotUi), needsExe: true },
  // 跨引擎保真：V 线与官方 Browser Use 采集的同源六帧，双侧不变量 + 几何 parity。
  // 经 CRABPAD_WEBREF_BROWSER_RESULTS 导入封印结果；缺采集/缺 exe 照记 FAIL，
  // 不从 shell 启动浏览器；工具在本轮新目录重新执行 crabpad --shot-ui。
  { ...TOOL('webref 跨引擎保真', 'node', [path.join('tools', 'check-webref.cjs')]), needsExe: true },
  // 第18档：同源空盒数学期望 + native/Edge 逐轴对照（物理容差仍为工具内的 1px）。
  // 工具负责缺 Edge/bundle/表等输入失败；verify 缺产品 exe 也照记 FAIL，不跳档。
  { ...TOOL('layout CSS 布局数学/双引擎', 'node', [path.join('tools', 'check-layout.cjs'), '--exe', EXE], gateLayout), needsExe: true },
]

const haveExe = fs.existsSync(EXE)
const haveToolsExe = fs.existsSync(TOOLS_EXE)
if (!haveExe) console.log(`verify: 缺 release 二进制 ${EXE}（先跑 tools/build-all.ps1）`)
if (!haveToolsExe) console.log(`verify: 缺工具壳 ${TOOLS_EXE}（先 cargo build --release --bin crabpad-tools）`)

function runAll() {
  for (const dir of [SHOT_DIR, LOG_DIR, TMP]) fs.mkdirSync(dir, { recursive: true })
  // 先清空上一轮的留底：闸门表改过名（第十五批 D：六个 `check-*.cjs` → 五个工具壳档）后，
  // 旧名字的日志会留在 `logs/` 里——`archive-evidence` 拿「日志数 == 闸门行数」对账时
  // 会被这份陈旧留底假配平。等价于 build-all ⓪ 步「删不干净即抛」的那条规矩。
  // 中断轮没有自己的结论；先移除旧表，不能让旧结论配上本轮局部日志。
  fs.rmSync(VERDICT, { force: true })
  fs.rmSync(NODE_JOURNAL, { force: true })
  for (const f of fs.readdirSync(LOG_DIR)) {
    if (f.endsWith('.txt')) fs.rmSync(path.join(LOG_DIR, f), { force: true })
  }
  const results = []
  const log = []
  log.push(`verify: repo=${REPO} exe=${haveExe ? '有' : '缺'} tools_exe=${haveToolsExe ? '有' : '缺'}`)
  for (const [i, step] of steps.entries()) {
    let res
    const missing = (step.needsExe && !haveExe) || (step.needsToolsExe && !haveToolsExe)
    if (missing) {
      const gone = step.needsToolsExe && !haveToolsExe ? TOOLS_EXE : EXE
      res = { out: '', status: null, error: new Error(`缺二进制 ${gone}`), secs: 0 }
    } else if (step.gate === gateNodeTests) {
      res = execNodeTests(step)
    } else {
      res = exec(step.file, step.args)
    }
    const g = step.gate(res.out, res)
    results.push({ name: step.name, ...g, secs: res.secs })
    fs.writeFileSync(path.join(LOG_DIR, `${i + 1}-${slug(step.name)}.txt`), res.out)
    log.push(`${g.ok ? 'PASS' : 'FAIL'}  ${step.name}  ${g.detail}  ${res.secs.toFixed(1)}s${res.error ? ` — ${res.error.message}` : ''}`)
    // 归因行只在红的时候进结论表（与屏显同口径）：`gateShotUi` 绿色时也会带最后四行
    // 输出作 tail，全量落表会让人以为绿轮里躺着四条失败归因。
    if (!g.ok) for (const line of g.badLines || []) log.push(`     | ${line}`)
    console.log(`verify: ${g.ok ? 'PASS' : 'FAIL'}  ${pad(step.name)} ${g.detail}${res.error ? ` — ${res.error.message}` : ''}`)
    if (!g.ok) for (const line of g.badLines || []) console.log(`         | ${line}`)
  }
  const failed = results.filter((r) => !r.ok)
  log.push(`总计: ${results.length} 项 / 通过 ${results.length - failed.length} / 失败 ${failed.length}`)
  log.push(`留底: logs/ 共 ${results.length} 个文件（raw stdout+stderr 未截断）`)
  fs.writeFileSync(VERDICT, log.join('\n') + '\n')
  console.log('')
  console.log(
    `verify: ${results.length} 项 / 通过 ${results.length - failed.length} / 失败 ${failed.length}` +
      (failed.length ? ` —— ${failed.map((f) => f.name).join('、')}` : ''),
  )
  if (failed.some((f) => f.name.startsWith('shot-'))) console.log(`verify: 截图档原始输出留底于 ${SHOT_DIR}`)
  console.log(`verify: 结论表 ${VERDICT}`)
  process.exit(failed.length ? 1 : 0)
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

// 闸门自身可被 tools/tests/verify-gates.test.cjs 直接喂日志断言（判据必须有区分力）。
module.exports = { exitOnly, gateShotAppFull, gateShotVline, gateShotUi, gateLayout, steps, slug }

if (require.main === module) runAll()
