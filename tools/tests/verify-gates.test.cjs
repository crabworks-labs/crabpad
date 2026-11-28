// tools/verify.cjs 判据的行为探针：闸门自己也得证明「红得起来」。
//
// 为什么不是只跑一遍全绿就算完：`--shot-app-full` / `--shot-vline` 失败时**退出码仍是 0**
// （见 verify.cjs 头注），若闸门只在绿色日志上验过，一次「打印塌了但 exit 照旧 0」的
// 故障会被当成一次通过——与 A.26b「静态锁必须配行为探针」是同一类坑。
// app/vline 的绿色/红色样本来自真机日志（红样 = menu_sub 塌帧那一轮）；
// shot-ui 六场景样本按输出契约构造，并故意注入缺场景/矛盾终态/漏记 FAIL。
const assert = require('node:assert/strict')
const test = require('node:test')
const path = require('node:path')
const fs = require('node:fs')
const { testTempRoot } = require('./helpers/project-temp.cjs')
const vm = require('node:vm')
const { spawnSync } = require('node:child_process')

const { exitOnly, gateShotAppFull, gateShotVline, gateShotUi, gateLayout, steps, slug } = require(path.join(__dirname, '..', 'verify.cjs'))

const res = (status, out = '') => ({ status, out, error: undefined, secs: 0 })

const APP_FULL_GREEN = [
  "shot-app: sif_typed PASS（宿主/JS/paint 三端一致）",
  'shot-app: sif-typed saved=target/verify/app-full/app-sif-typed.png assert=PASS',
  'shot-app: settings_scrolled PASS（滚到内容底且末组尾部可见）',
  'shot-app: settings-scrolled saved=target/verify/app-full/app-settings-scrolled.png assert=PASS',
  'shot-app: done saved=target/verify/app-full/app-done.png assert=PASS',
  'shot-app: done fails=0 plan=sif-typed,settings-scrolled,done chrome_diag={"mode":"app-full","acts":0,"outbound":0,"listeners":1,"msgOpen":false,"error":"","warn":""} overlay_diag= PASS(app-full 帧表全绿)',
].join('\n')

// 真机红样（2026-10-23 抓到的一轮 menu_sub 塌）：终态行 fails=2、但退出码 0。
const APP_FULL_RED = [
  'shot-app: menu_tap idx=0 node=8 ops=273',
  'shot-app: menu_sub PASS=false',
  'shot-app: menu_sub 归因 host=缺「最近的工作区」行 submenu=无 rect/尺寸未展开 sub_x=None dd_right=None 贴边=false 悬停归属=false hover=Some(58) 父下拉含新建=false',
  'shot-app: menu-sub saved=target/verify/app-full/app-menu-sub.png assert=FAIL',
  'shot-app: sif-typed saved=target/verify/app-full/app-sif-typed.png assert=PASS',
  'shot-app: done fails=2 chrome_diag={"mode":"app-full"} overlay_diag= FAIL',
].join('\n')

test('exitOnly：退出码即结论，非零与 spawn 失败都算红', () => {
  assert.equal(exitOnly('anything', res(0)).ok, true)
  assert.equal(exitOnly('boom', res(1)).ok, false)
  assert.equal(exitOnly('', { status: null, out: '', error: new Error('ENOENT'), secs: 0 }).ok, false)
})

test('shot-app-full：退出码 0 不构成通过，必须读终态行 fails=0', () => {
  const g = gateShotAppFull(APP_FULL_GREEN, res(0))
  assert.equal(g.ok, true, g.detail)
  assert.match(g.detail, /帧=3 fails=0/)

  const red = gateShotAppFull(APP_FULL_RED, res(0))
  assert.equal(red.ok, false, 'fails=2 而 exit=0 —— 这一轮必须是红')
  assert.match(red.detail, /fails=2/)
  assert.ok(
    red.badLines.some((l) => l.includes('归因') && l.includes('缺「最近的工作区」行')),
    `归因行必须原样上屏：${red.badLines.join(' | ')}`,
  )
})

test('shot-app-full：终态行与帧表互相矛盾时也判红', () => {
  // fails=0 但画面里躺着一条 assert=FAIL（两处记账对不上＝闸门不可信）
  const contradictory = APP_FULL_GREEN.replace('done fails=0', 'done fails=0').concat(
    '\nshot-app: mystery saved=x assert=FAIL',
  )
  assert.equal(gateShotAppFull(contradictory, res(0)).ok, false)
  // 半路崩：没有终态行
  assert.equal(gateShotAppFull('shot-app: base saved=x assert=PASS', res(0)).ok, false)
  // 一帧未出：全绿终态行也不认
  assert.equal(gateShotAppFull('shot-app: done fails=0 PASS(app-full 帧表全绿)', res(0)).ok, false)
  // 结构级 FAIL（不进帧账目，如 single_rope）——画面行全 PASS 也要红
  assert.equal(
    gateShotAppFull(
      APP_FULL_GREEN.replace('done fails=0', 'shot-app: single_rope FAIL（两份 rope）\nshot-app: done fails=1'),
      res(0),
    ).ok,
    false,
  )
  // 只进 failures 账目、输出里不留 FAIL 字样的一轮：`done fails=` 是唯一线索，
  // 这条判据不冗余——去掉它这一轮就假绿（变异体已实测）。
  assert.equal(gateShotAppFull(APP_FULL_GREEN.replace('done fails=0', 'done fails=1'), res(0)).ok, false)
})

test('shot-app-full：缺帧、同名覆盖、乱序、重复终态或终态后补写不能过闸', () => {
  const lines = APP_FULL_GREEN.split('\n')
  for (const output of [
    lines.filter((_, i) => i !== 1),
    lines.map((line, i) => i === 3 ? lines[1] : line),
    [lines[3], lines[1], ...lines.slice(4)],
    [...lines, lines.at(-1)],
    [...lines.filter((_, i) => i !== 4), lines[4]],
    lines.map(l => l.replace('plan=sif-typed,settings-scrolled,done', 'plan=sif-typed,sif-typed,done')),
  ]) {
    const gate = gateShotAppFull(output.join('\r\n'), res(0))
    assert.equal(gate.ok, false, output.join('\n'))
    assert.ok(gate.badLines.length)
  }
})

test('shot-vline：两条 verdict 逐条点名，缺一条即红', () => {
  const green = [
    'shot-vline: frame0=a.png frame1=b.png btn_id=4 geometry=960x560->960x560',
    'shot-vline: diff_px=26468 max_delta=246.00 PASS(点击回流生效)',
    'shot-vline: img_box=Some((456.0, 291.0, 48.0, 48.0)) img_px=Some([255, 0, 0, 255]) PASS(img 解码像素上屏)',
    'shot-vline: tree_alive=6',
  ].join('\n')
  assert.equal(gateShotVline(green, res(0)).ok, true)
  assert.equal(gateShotVline(green + '\n' + green.split('\n')[1], res(0)).ok, false, '重复判据不能充数')
  assert.equal(
    gateShotVline(green.replace('PASS(img 解码像素上屏)', 'FAIL(img 未上屏)'), res(0)).ok,
    false,
    'FAIL( 换掉 PASS( 必须翻红（退出码同样是 0）',
  )
  assert.equal(gateShotVline(green.split('\n').slice(0, 2).join('\n'), res(0)).ok, false)
  assert.equal(gateShotVline('', res(0)).ok, false)
})

const UI_SCENES = ['mbox', 'banner', 'fileicon', 'about', 'naiveselect', 'scaffold']
const UI_TERMINAL = `shot-ui: scenes=[${UI_SCENES.join(',')}] failed=[] ALL PASS`
const UI_GREEN = [
  'shot-mbox: node_assert=truetruetrue pixel=true diag=true PASS(MessageBox 闭环)',
  'shot-banner: node_assert=truetrue pixel=true diag=true PASS(RecoveryBanner 闭环)',
  'shot-fileicon: node_assert=truetrue pixel=true diag=true PASS(FileIcon 属性/回退/像素闭环)',
  'shot-about: mount=true busy=true tick=true done=true close=true unmount=true pixel=true diag=true PASS(AboutDialog 生命周期/回包闭环)',
  'shot-naiveselect: assert=truetruetrue PASS(naive 下拉基准)',
  'shot-scaffold: checks=12 failed=0 PASS(组件脚手架交互)',
  UI_TERMINAL,
].join('\n')

function assertUiRed(out, message) {
  const gate = gateShotUi(out, res(0))
  assert.equal(gate.ok, false, message)
  assert.ok(gate.badLines.length > 0, `红样必须带归因：${message}`)
}

test('shot-ui：六场景唯一终态 ALL PASS 通过，兼容 CRLF 与场景重排', () => {
  for (const out of [
    UI_GREEN,
    `${UI_GREEN.replace(/\n/g, '\r\n')}\r\n`,
    UI_GREEN.replace(UI_SCENES.join(','), [...UI_SCENES].reverse().join(',')),
  ]) {
    const gate = gateShotUi(out, res(0))
    assert.equal(gate.ok, true, gate.detail)
  }
})

test('shot-ui：缺失、空或部分场景列表不能靠 ALL PASS 过关', async (t) => {
  for (const [label, terminal] of [
    ['终态缺失', ''],
    ['场景字段缺失', 'shot-ui: failed=[] ALL PASS'],
    ['空场景表', 'shot-ui: scenes=[] failed=[] ALL PASS'],
    ['空白场景表', 'shot-ui: scenes=[ ] failed=[] ALL PASS'],
    ['旧四场景表', 'shot-ui: scenes=[mbox,banner,fileicon,about] failed=[] ALL PASS'],
    ['仅有 scaffold', 'shot-ui: scenes=[scaffold] failed=[] ALL PASS'],
    ...UI_SCENES.map((scene) => [
      `缺 ${scene}`,
      `shot-ui: scenes=[${UI_SCENES.filter((name) => name !== scene).join(',')}] failed=[] ALL PASS`,
    ]),
  ]) {
    await t.test(label, () => assertUiRed(UI_GREEN.replace(UI_TERMINAL, terminal), label))
  }
})

test('shot-ui：重复、空项或未知场景名都判红', async (t) => {
  for (const [label, scenes] of [
    ['重复 scaffold', [...UI_SCENES, 'scaffold'].join(',')],
    ['重复替代所需场景', UI_SCENES.map((name) => name === 'scaffold' ? 'naiveselect' : name).join(',')],
    ['空项', `${UI_SCENES.join(',')},`],
    ['额外未知场景', [...UI_SCENES, 'unknown'].join(',')],
    ['未知名替代 scaffold', UI_SCENES.map((name) => name === 'scaffold' ? 'unknown' : name).join(',')],
  ]) {
    await t.test(label, () => assertUiRed(UI_GREEN.replace(UI_SCENES.join(','), scenes), label))
  }
})

test('shot-ui：重复或冲突终态不能靠其中一条绿色过关', async (t) => {
  const redTerminal = UI_TERMINAL.replace('failed=[] ALL PASS', 'failed=[scaffold] FAIL')
  for (const [label, out] of [
    ['重复绿色终态', `${UI_GREEN}\n${UI_TERMINAL}`],
    ['先绿后红', `${UI_GREEN}\n${redTerminal}`],
    ['先红后绿', `${redTerminal}\n${UI_GREEN}`],
    ['缩进的重复终态', `${UI_GREEN}\n  ${UI_TERMINAL}`],
    ['缩进的冲突终态', `\t${redTerminal}\n${UI_GREEN}`],
    ['同一行拼接两条', `${UI_GREEN} ${UI_TERMINAL}`],
    ['格式损坏的额外终态', `${UI_GREEN}\nshot-ui: scenes=[]`],
    ['缺场景字段的额外终态', `${UI_GREEN}\nshot-ui: failed=[scaffold] FAIL`],
  ]) {
    await t.test(label, () => assertUiRed(out, label))
  }
})

test('shot-ui：损坏或非绿色终态必须判红', async (t) => {
  for (const [label, terminal] of [
    ['failed 非空却称 ALL PASS', UI_TERMINAL.replace('failed=[]', 'failed=[scaffold]')],
    ['failed 空白而非空数组', UI_TERMINAL.replace('failed=[]', 'failed=[ ]')],
    ['缺 failed', UI_TERMINAL.replace(' failed=[]', '')],
    ['缺 ALL PASS', UI_TERMINAL.replace(' ALL PASS', '')],
    ['失败终态', UI_TERMINAL.replace('ALL PASS', 'FAIL')],
    ['绿色前缀后带 FAIL', `${UI_TERMINAL} FAIL`],
    ['行首伪装终态', `diagnostic: ${UI_TERMINAL}`],
    ['单词前缀不是 ALL PASS', `${UI_TERMINAL}ING`],
  ]) {
    await t.test(label, () => assertUiRed(UI_GREEN.replace(UI_TERMINAL, terminal), label))
  }
})

test('shot-ui：每个场景的 FAIL token 都压过绿色终态，包括裸 FAIL', async (t) => {
  for (const scene of [...UI_SCENES, 'future-scene']) {
    for (const failure of ['FAIL(子判据塌)', 'FAIL', 'FAIL（子判据塌）', 'assert=FAIL', 'FAIL: 子判据塌']) {
      await t.test(`${scene} ${failure}`, () => {
        const line = `shot-${scene}: ${failure}`
        for (const out of [`${line}\n${UI_GREEN}`, `${UI_GREEN}\n${line}`]) {
          assertUiRed(out, line)
          assert.ok(gateShotUi(out, res(0)).badLines.includes(line), `必须保留原始失败行：${line}`)
        }
      })
    }
  }
})

test('shot-ui：终态或场景为绿也不能覆盖非零退出码与 spawn 失败', () => {
  assert.equal(gateShotUi(UI_GREEN, res(1)).ok, false)
  assert.equal(gateShotUi(UI_GREEN, { ...res(0), error: new Error('ENOENT') }).ok, false)
  assert.equal(gateShotUi('', { ...res(null), error: new Error('ENOENT') }).ok, false)
  assertUiRed(UI_GREEN.replace('failed=[] ALL PASS', 'failed=[about] FAIL'), '红终态且退出码 0')
})

// layout 样本按 check-layout.cjs 的逐 pair / 终态输出契约构造；不启动浏览器。
const LAYOUT_PAIRS = Array.from({ length: 34 }, (_, i) => [1, 1.5, 2].map((dpi) =>
  `layout: PASS case=case-${i + 1} dpi=${dpi} checks=36 failures=0`,
)).flat()
const LAYOUT_TERMINAL = 'layout: verdict: PASS pairs=102/102 failures=0 output=target/verify/layout/fixture'
const LAYOUT_GREEN = [...LAYOUT_PAIRS, 'layout: boundary=unsupported (not certified)', LAYOUT_TERMINAL].join('\n')
// 尚未接入专用闸时，旧的通用判据只能看退出码；RED 探针应证明它会放过红日志。
const evaluateLayout = (out, result) => (gateLayout || exitOnly)(out, result)

function assertLayoutRed(out, message, result = res(0)) {
  const gate = evaluateLayout(out, result)
  assert.equal(gate.ok, false, message)
  assert.ok(gate.badLines.length > 0, `红样必须带归因：${message}`)
}

test('layout：102 个唯一配对与完整唯一 PASS 终态才通过，兼容 CRLF', () => {
  for (const out of [LAYOUT_GREEN, `${LAYOUT_GREEN.replace(/\n/g, '\r\n')}\r\n`, LAYOUT_GREEN.replace(/ output=[^\n]+$/, '')]) {
    const gate = evaluateLayout(out, res(0))
    assert.equal(gate.ok, true, gate.detail)
    assert.match(gate.detail, /pairs=102\/102/)
    assert.match(gate.detail, /failures=0/)
  }
})

test('layout：终态缺失、损坏或计数不满不能靠 exit=0 过关', async (t) => {
  for (const [label, terminal] of [
    ['无终态', ''],
    ['漏 pair', LAYOUT_TERMINAL.replace('102/102', '101/102')],
    ['缺少整组', LAYOUT_TERMINAL.replace('102/102', '99/99')],
    ['多 pair', LAYOUT_TERMINAL.replace('102/102', '103/102')],
    ['缺 pairs', 'layout: verdict: PASS failures=0'],
    ['缺 failures', 'layout: verdict: PASS pairs=102/102'],
    ['failures 非零', LAYOUT_TERMINAL.replace('failures=0', 'failures=1')],
    ['失败终态', LAYOUT_TERMINAL.replace('verdict: PASS', 'verdict: FAIL')],
    ['只有数字前缀', LAYOUT_TERMINAL.replace('failures=0', 'failures=00')],
    ['负计数', LAYOUT_TERMINAL.replace('failures=0', 'failures=-1')],
    ['PASS 单词前缀', LAYOUT_TERMINAL.replace('verdict: PASS', 'verdict: PASSING')],
    ['行首伪装', `diagnostic: ${LAYOUT_TERMINAL}`],
    ['绿色前缀后有垃圾字段', 'layout: verdict: PASS pairs=102/102 failures=0 garbage'],
  ]) {
    await t.test(label, () => assertLayoutRed(LAYOUT_GREEN.replace(LAYOUT_TERMINAL, terminal), label))
  }
})

test('layout：重复或冲突终态不能择一绿色，缩进与同一行拼接也拒收', async (t) => {
  const red = LAYOUT_TERMINAL.replace('verdict: PASS', 'verdict: FAIL').replace('failures=0', 'failures=1')
  for (const [label, out] of [
    ['重复绿色', `${LAYOUT_GREEN}\n${LAYOUT_TERMINAL}`],
    ['先绿后红', `${LAYOUT_GREEN}\n${red}`],
    ['先红后绿', `${red}\n${LAYOUT_GREEN}`],
    ['缩进重复', `${LAYOUT_GREEN}\n  ${LAYOUT_TERMINAL}`],
    ['同一行拼接', `${LAYOUT_GREEN} ${LAYOUT_TERMINAL}`],
    ['额外坏终态', `${LAYOUT_GREEN}\nlayout: verdict:`],
  ]) {
    await t.test(label, () => assertLayoutRed(out, label))
  }
})

test('layout：漏记、重复或损坏逐 pair 行不能靠 102/102 终态遮住', async (t) => {
  for (const [label, out] of [
    ['仅终态', LAYOUT_TERMINAL],
    ['漏一行', LAYOUT_GREEN.replace(`${LAYOUT_PAIRS[0]}\n`, '')],
    ['重复一行替代另一行', LAYOUT_GREEN.replace(LAYOUT_PAIRS[0], LAYOUT_PAIRS[1])],
    ['额外一行', `${LAYOUT_PAIRS[0]}\n${LAYOUT_GREEN}`],
    ['非法 DPI', LAYOUT_GREEN.replace('dpi=1 checks=', 'dpi=3 checks=')],
    ['遗漏子判据', LAYOUT_GREEN.replace('checks=36', 'checks=0')],
    ['pair 声称通过却有失败数', LAYOUT_GREEN.replace('checks=36 failures=0', 'checks=36 failures=1')],
  ]) {
    await t.test(label, () => assertLayoutRed(out, label))
  }
})

test('layout：任何独立 FAIL 标记都压过绿色终态并原样留下归因', async (t) => {
  for (const line of [
    'layout: FAIL case=flex-wrap dpi=2 deltaPhysical=1.5 tolerancePhysical=1',
    'layout: FAIL Native binary missing',
    'layout: FAIL Browser oracle missing: Microsoft Edge',
    'layout: FAIL {"caseId":"flex-wrap","dpi":2,"message":"axis mismatch"}',
    'layout: FAIL',
    'layout: assert=FAIL',
    'layout-json: FAIL missing source seal',
  ]) {
    await t.test(line, () => {
      for (const out of [`${line}\n${LAYOUT_GREEN}`, `${LAYOUT_GREEN}\n${line}`]) {
        assertLayoutRed(out, line)
        assert.ok(evaluateLayout(out, res(0)).badLines.includes(line), `必须保留原始失败行：${line}`)
      }
    })
  }
})

test('layout：完整绿色输出仍不能覆盖非零退出码或 spawn 失败', () => {
  assertLayoutRed(LAYOUT_GREEN, '非零退出码', res(1))
  assertLayoutRed(LAYOUT_GREEN, 'spawn 失败', { ...res(0), error: new Error('ENOENT') })
  assertLayoutRed('', '缺 exe', { ...res(null), error: new Error('缺二进制 crabpad.exe') })
})

test('layout：真实工具缺 exe 输出判红（在调用浏览器之前失败）', () => {
  const missing = path.join(__dirname, 'missing-layout-native.exe')
  assert.equal(fs.existsSync(missing), false)
  const result = spawnSync(process.execPath, [path.join(__dirname, '..', 'check-layout.cjs'), '--exe', missing], {
    encoding: 'utf8', cwd: path.join(__dirname, '..', '..'),
  })
  assert.ifError(result.error)
  assert.equal(result.status, 1)
  const out = `${result.stdout || ''}${result.stderr || ''}`
  assert.match(out, /layout: FAIL Error: Native binary missing:/)
  assertLayoutRed(out, '真实缺件日志即使误退 0 也必须红', res(0))
})

test('layout：接入第18档，缺产品 exe 不跳过，调用姿势与专用判据同批锁住', () => {
  assert.equal(typeof gateLayout, 'function', '必须提供布局专用判据，不能退回 exitOnly')
  const layout = steps.filter((step) => step.args[0] === path.join('tools', 'check-layout.cjs'))
  assert.equal(layout.length, 1, 'check-layout 必须恰好接入一档')
  assert.equal(steps.indexOf(layout[0]), 17, '既有17档顺序不得漂移')
  assert.equal(layout[0].file, 'node')
  assert.equal(layout[0].gate, gateLayout)
  assert.equal(layout[0].needsExe, true, '缺产品 exe 必须记 FAIL')
  assert.equal(layout[0].args[1], '--exe', '显式透传 verify 的产品路径，含 CARGO_TARGET_DIR')
  const shotUi = steps.find((step) => step.args[0] === '--shot-ui')
  assert.equal(layout[0].args[2], shotUi.file)
})

const NODE_ARGS = ['--test', '--test-concurrency=1', '--test-reporter=./tools/lib/node-file-receipts.cjs',
  'tools/tests/*.test.cjs', 'backend/tools/tests/*.test.cjs']

test('工具全量闸门串行运行所有测试文件，不通过子集或缩短分母避开原生启动竞争', () => {
  const tools = steps.find(step => step.name === 'node --test tools/tests + backend/tools/tests')
  assert.ok(tools)
  assert.equal(tools.file, 'node')
  assert.deepEqual(tools.args, NODE_ARGS)
})

test('闸门表：装载预检五档走工具壳，check-ui 档不再回来', () => {
  const names = steps.map((s) => s.name)
  assert.equal(steps.length, 18, 'scaffold 仍扩充 shot-ui；CSS 布局数学/双引擎对照独立成第18档')
  const shotUi = steps.filter((s) => s.args[0] === '--shot-ui')
  assert.equal(shotUi.length, 1, '六场景仍由同一个 shot-ui 闸门收口')
  assert.equal(shotUi[0].gate, gateShotUi)
  assert.equal(shotUi[0].needsExe, true, '缺产品 exe 必须记 FAIL')
  assert.equal(new Set(names).size, names.length, '闸门名重复 = 同一判据记两遍，总数会骗人')
  for (const face of ['bridge', 'app', 'chrome', 'kernel', 'stores']) {
    const hit = steps.find((s) => s.name.startsWith(`check-${face} `))
    assert.ok(hit, `缺 check-${face} 档`)
    // 调用姿势是判据的一部分：跑 Node 假 V8 也算「绿」，但那不是产品真正执行的 QuickJS
    assert.equal(hit.args[0], `check-${face}`, `check-${face} 档应调工具壳同名子命令，实为 ${hit.args[0]}`)
    assert.equal(path.basename(hit.file).toLowerCase(), 'crabpad-tools.exe')
    assert.equal(hit.needsToolsExe, true, '缺工具壳必须记 FAIL，不能静默跳过')
  }
  assert.ok(!names.some((n) => n.startsWith('check-ui')), 'check-ui.cjs 已删：判据在 --shot-ui 与 scene_mbox 的 frame0_no_dialog')
})

const nodeFiles = ['tools/tests/ui.test.cjs', 'backend/tools/tests/backend.test.cjs']
const counts = tests => ({ tests, passed: tests, failed: 0, cancelled: 0, skipped: 0, todo: 0, topLevel: tests, suites: 0 })
function journalRows() {
  return [
    { kind: 'run-begin', pid: 137 },
    ...nodeFiles.flatMap(file => [
      { kind: 'file-begin', file }, { kind: 'file-end', file, status: 'PASS', counts: counts(1) },
    ]),
    { kind: 'runner-summary', counts: counts(2), success: true, openFiles: [] },
  ].map(row => ({ version: 1, run: '5555d021-b583-4728-986e-f941140caff4', ...row }))
}

const NODE_TAP = 'TAP version 13\nok 1 - a\nok 2 - b\n1..2\n# tests 2\n# suites 0\n# pass 2\n# fail 0\n# cancelled 0\n# skipped 0\n# todo 0\n# duration_ms 2.3\n'
function simulateVerifier(layoutOutput, extraStep = false, { rows = journalRows(), files = nodeFiles, status = 0,
  stdout = NODE_TAP, stderr = '', env = {} } = {}) {
  const printed = [], written = [], exits = [], executions = []
  const moduleStub = { exports: {} }
  const requireStub = (name) => {
    if (name === 'path') return path
    if (name === 'fs') return {
      existsSync: () => true, mkdirSync() {}, readdirSync: () => [], rmSync() {},
      globSync: pattern => files.filter(f => path.posix.dirname(f) === path.posix.dirname(pattern)),
      readFileSync: file => {
        assert.equal(path.basename(file), 'node-test-files.jsonl')
        if (rows === null) throw Error('ENOENT: node-test-files.jsonl')
        return typeof rows === 'string' ? rows : rows.map(r => JSON.stringify(r)).join('\n') + '\n'
      },
      writeFileSync: (file, value) => written.push({ file, value }),
    }
    if (name === 'child_process') return { spawnSync: (_file, args, options) => {
      executions.push({ file: _file, args: [...args], env: { ...options.env } })
      let out = ''
      if (args[0] === path.join('tools', 'check-layout.cjs')) out = layoutOutput
      if (args[0] === '--shot-app-full') out = APP_FULL_GREEN
      if (args[0] === '--shot-vline') out = 'shot-vline: PASS(点击回流生效)\nshot-vline: PASS(img 解码像素上屏)'
      if (args[0] === '--shot-ui') out = UI_GREEN
      if (args[0] === '--test') return { pid: 137, status, stdout, stderr }
      return { pid: 137, status: 0, stdout: out, stderr: '' }
    } }
    throw new Error(`Unexpected dependency ${name}`)
  }
  const context = vm.createContext({
    require: requireStub, module: moduleStub, __dirname: path.join(__dirname, '..'),
    console: { log: (value = '') => printed.push(value) },
    process: { env: { CARGO_TARGET_DIR: 'selected target', CRABPAD_NODE_TEST_JOURNAL: 'stale-from-caller', ...env }, exit: (code) => exits.push(code) },
  })
  // 真跑 verify 编排与写证据逻辑，仅隔离外部进程/磁盘，绝不调浏览器或清理真实 logs。
  vm.runInContext(fs.readFileSync(path.join(__dirname, '..', 'verify.cjs'), 'utf8'), context)
  vm.runInContext(`${extraStep ? "steps.push({ ...steps[0], name: 'count probe' });" : ''} runAll()`, context)
  return { out: printed.join('\n'), written, exits, executions }
}

test('工具全量调用实际传入串行参数且保留完整 glob', () => {
  const result = simulateVerifier(LAYOUT_GREEN)
  const calls = result.executions.filter(call => call.file === 'node' && call.args[0] === '--test')
  assert.equal(calls.length, 1)
  assert.deepEqual(calls[0].args, NODE_ARGS)
  const selectedTmp = path.resolve(__dirname, '../../selected target/tmp')
  assert.equal(calls[0].env.TEMP, selectedTmp)
  assert.equal(calls[0].env.TMP, selectedTmp)
  assert.equal(calls[0].env.CRABPAD_TEST_TMP, selectedTmp)
  assert.equal(calls[0].env.CARGO_TARGET_DIR, path.resolve(__dirname, '../../selected target'))
  assert.equal(calls[0].env.CRABPAD_NODE_TEST_JOURNAL, path.resolve(__dirname, '../../selected target/verify/node-test-files.jsonl'))
  assert.ok(result.executions.filter(c => c !== calls[0]).every(c => !('CRABPAD_NODE_TEST_JOURNAL' in c.env)))
})

test('Node 门同时要求本次进程退出 0 和完整逐文件留底', () => {
  const good = simulateVerifier(LAYOUT_GREEN)
  assert.deepEqual(good.exits, [0])
  assert.match(good.out, /PASS\s+node --test[^\n]*exit=0[^\n]*文件=2\/2/)
  const rows = journalRows()
  for (const [cause, data] of [
    ['缺回执', { rows: null }], ['截断 JSON', { rows: '{"kind":' }], ['缺整轮终态', { rows: rows.slice(0, -1) }],
    ['旧 PID', { rows: [{ ...rows[0], pid: 138 }, ...rows.slice(1)] }],
    ['混轮', { rows: [rows[0], { ...rows[1], run: 'other' }, ...rows.slice(2)] }],
    ['少文件', { rows: [rows[0], rows[1], rows[2], rows.at(-1)] }],
    ['重复文件替代另一文件', { rows: [rows[0], rows[1], rows[2], rows[1], rows[2], rows.at(-1)] }],
    ['文件未完成', { rows: rows.filter((_, i) => i !== 4) }],
    ['无用例', { rows: rows.map((r, i) => i === 2 ? { ...r, status: 'NO_CASE_SUMMARY', counts: null } : r) }],
    ['进程后置失败', { rows: rows.map((r, i) => i === 2 ? { ...r, status: 'FAIL' } : r) }],
    ['汇总数与文件数不符', { rows: [...rows.slice(0, -1), { ...rows.at(-1), counts: counts(3) }] }],
    ['一个目录没有测试文件', { files: nodeFiles.slice(0, 1) }],
    ['绿回执不能覆盖非零退出码', { status: 1 }],
  ]) {
    const result = simulateVerifier(LAYOUT_GREEN, false, data)
    assert.deepEqual(result.exits, [1], cause)
    assert.match(result.out, /FAIL\s+node --test/, cause)
  }
})

test('Node 真实失败的用例不能抹掉已完成的文件数或失败文件名', () => {
  const rows = journalRows()
  rows[4] = { ...rows[4], status: 'FAIL', counts: { ...counts(1), passed: 0, failed: 1 } }
  rows[5] = { ...rows[5], success: false, counts: { ...counts(2), passed: 1, failed: 1 } }
  const result = simulateVerifier(LAYOUT_GREEN, false, { rows, status: 1 })
  assert.match(result.out, /FAIL\s+node --test[^\n]*exit=1[^\n]*文件=2\/2/)
  assert.ok(result.out.includes(nodeFiles[1]))
  assert.deepEqual(result.exits, [1])
})

test('Node 的标准 TAP 终态必须在 stdout 且与当前回执一致，截断不能误判通过', () => {
  for (const data of [{ stdout: '' }, { stdout: '', stderr: NODE_TAP },
    { stdout: NODE_TAP.replace('# pass 2\n# fail 0', '# pass 1\n# fail 1') },
    { stdout: NODE_TAP.replace('1..2', '1..1') }, { stdout: NODE_TAP.replace('# todo 0\n', '') }]) {
    const result = simulateVerifier(LAYOUT_GREEN, false, data)
    assert.deepEqual(result.exits, [1], JSON.stringify(data))
    assert.match(result.out, /TAP/)
  }
})

test('Node 串行文件区间不可重叠，五类结果之和必须等于用例数', () => {
  const rows = journalRows()
  for (const [evidence, cause] of [
    [{ rows: [rows[0], rows[1], rows[3], rows[2], rows[4], rows[5]] }, /串行文件回执顺序无效/],
    [{ rows: rows.map(v => v.counts ? { ...v, counts: { ...v.counts, passed: 0 } } : v),
      stdout: NODE_TAP.replace('# pass 2', '# pass 0') }, /文件结果数不配平/],
  ]) {
    const result = simulateVerifier(LAYOUT_GREEN, false, evidence)
    assert.deepEqual(result.exits, [1])
    assert.match(result.out, cause)
  }
})

test('Node 末行损坏仍保留已刷盘前缀的真实计数，始终 exit 1', () => {
  const r = journalRows().slice(0, 4).map(row => JSON.stringify(row)).join('\n')
  for (const tail of ['{"kind"', '{broken}\n']) {
    const result = simulateVerifier(LAYOUT_GREEN, false, { rows: r + '\n' + tail })
    assert.match(result.out, /FAIL\s+node --test[^\n]*文件=1\/2[^\n]*用例=1/)
    assert.match(result.out, /第 5 行/)
    assert.deepEqual(result.exits, [1])
  }
})

test('Node 全量闸门拒绝继承 runner 选项，不启动受影响的测试子进程', () => {
  for (const env of [{ NODE_OPTIONS: '--test-skip-pattern=fixture' }, { Node_Options: '--test-reporter-destination=elsewhere' },
    { NODE_TEST_CONTEXT: 'child-v8' }]) {
    const result = simulateVerifier(LAYOUT_GREEN, false, { env })
    assert.deepEqual(result.exits, [1])
    assert.ok(!result.executions.some(c => c.args[0] === '--test'))
    assert.match(result.out, /NODE_OPTIONS|NODE_TEST_CONTEXT/i)
  }
  const clean = simulateVerifier(LAYOUT_GREEN, false, { env: { Crabpad_Node_Test_Journal: 'foreign' } })
  assert.ok(clean.executions.every(c => !('Crabpad_Node_Test_Journal' in c.env)))
})

test('真实 verify 在从外部 cwd 选择的 target 落下两目录回执，原始 TAP 仍单独归档', t => {
  const base = fs.realpathSync(testTempRoot(path.resolve(__dirname, '../..')))
  const root = fs.mkdtempSync(path.join(base, 'crabpad-gate13-'))
  t.after(() => {
    const safe = fs.realpathSync(root)
    assert.equal(path.dirname(safe), base)
    assert.ok(path.basename(safe).startsWith('crabpad-gate13-'))
    fs.rmSync(safe, { recursive: true, force: true })
  })
  const tools = path.join(root, 'tools')
  for (const dir of ['tools/tests', 'tools/lib', 'backend/tools/tests']) fs.mkdirSync(path.join(root, dir), { recursive: true })
  fs.copyFileSync(path.join(__dirname, '../verify.cjs'), path.join(tools, 'verify.cjs'))
  const reporter = 'lib/node-file-receipts.cjs'
  if (fs.existsSync(path.join(__dirname, '..', reporter))) fs.copyFileSync(path.join(__dirname, '..', reporter), path.join(tools, reporter))
  for (const file of nodeFiles) fs.writeFileSync(path.join(root, file), `require('node:test')('real fixture', () => {})\n`)
  const selected = 'selected target'
  const verifyDir = path.join(root, selected, 'verify')
  fs.mkdirSync(verifyDir, { recursive: true })
  const journal = path.join(verifyDir, 'node-test-files.jsonl')
  fs.writeFileSync(journal, 'stale previous run\n')
  const env = { ...process.env, CARGO_TARGET_DIR: selected, CRABPAD_NODE_TEST_JOURNAL: path.join(root, 'caller.jsonl') }
  delete env.NODE_TEST_CONTEXT
  const child = spawnSync(process.execPath, [path.join(tools, 'verify.cjs')], {
    env, cwd: base, encoding: 'utf8', timeout: 30000, windowsHide: true,
  })
  assert.ifError(child.error)
  // Fixture deliberately has no release executables. The only green we assert is gate 13.
  assert.equal(child.status, 1)
  assert.match(child.stdout, /PASS\s+node --test[^\n]*文件=2\/2/)
  const rows = fs.readFileSync(journal, 'utf8').trimEnd().split('\n').map(line => JSON.parse(line))
  assert.deepEqual(rows.filter(r => r.kind === 'file-end').map(r => r.file).sort(), [...nodeFiles].sort())
  assert.equal(rows.at(-1).counts.tests, 2)
  assert.equal(fs.existsSync(env.CRABPAD_NODE_TEST_JOURNAL), false)
  assert.equal(fs.existsSync(path.join(root, 'target')), false)
  const logs = fs.readdirSync(path.join(verifyDir, 'logs'))
  assert.equal(logs.length, 18)
  assert.match(fs.readFileSync(path.join(verifyDir, 'logs', logs.find(n => n.startsWith('13-'))), 'utf8'), /^TAP version 13[\s\S]*# pass 2\b/m)
  const filtered = spawnSync(process.execPath, [path.join(tools, 'verify.cjs')], {
    env: { ...env, NODE_OPTIONS: '--test-name-pattern=does-not-match-fixture' }, cwd: base,
    encoding: 'utf8', timeout: 30000, windowsHide: true,
  })
  assert.ifError(filtered.error)
  assert.equal(filtered.status, 1)
  assert.match(filtered.stdout, /FAIL\s+node --test[^\n]*NODE_OPTIONS/)
  assert.equal(fs.existsSync(journal), false, '拒绝过滤的这轮不能留下上轮的绿色回执')
})

test('layout：编排将失败日志纳入18档终态、原始留底与退出码', () => {
  const result = simulateVerifier(LAYOUT_GREEN.replace('pairs=102/102', 'pairs=101/102'))
  assert.deepEqual(result.exits, [1])
  assert.match(result.out, /verify: 18 项 \/ 通过 17 \/ 失败 1/)
  const raw = result.written.filter(({ file }) => path.dirname(file).endsWith('logs'))
  assert.equal(raw.length, 18)
  assert.ok(raw.some(({ file, value }) => path.basename(file).startsWith('18-') && value.includes('pairs=101/102')))
  const verdict = result.written.find(({ file }) => path.basename(file) === 'verdict.txt')
  assert.match(verdict.value, /总计: 18 项 \/ 通过 17 \/ 失败 1/)
  assert.match(verdict.value, /留底: logs\/ 共 18 个文件/)
})

test('layout：终态与留底数量来自实际 steps，不写死18', () => {
  const result = simulateVerifier(LAYOUT_GREEN, true)
  assert.deepEqual(result.exits, [0])
  assert.match(result.out, /verify: 19 项 \/ 通过 19 \/ 失败 0/)
  const verdict = result.written.find(({ file }) => path.basename(file) === 'verdict.txt')
  assert.match(verdict.value, /总计: 19 项 \/ 通过 19 \/ 失败 0/)
  assert.match(verdict.value, /留底: logs\/ 共 19 个文件/)
})

test('编排在首个子进程前移除旧结论，半途异常不能留下旧结论配新日志', () => {
  const verdict = path.join(__dirname, '..', '..', 'target', 'verify', 'verdict.txt')
  const journal = path.join(path.dirname(verdict), 'node-test-files.jsonl')
  const files = new Map([[verdict, 'previous complete verdict'], [journal, 'previous file receipts']])
  let launches = 0
  const moduleStub = { exports: {} }
  const context = vm.createContext({
    require: (name) => {
      if (name === 'path') return path
      if (name === 'fs') return {
        existsSync: () => true, mkdirSync() {}, readdirSync: () => [],
        rmSync: (file) => files.delete(file),
        writeFileSync: (file, value) => files.set(file, value),
      }
      if (name === 'child_process') return { spawnSync: () => {
        launches += 1
        if (launches === 2) throw new Error('interrupted gate probe')
        return { status: 0, stdout: 'first gate output', stderr: '' }
      } }
      throw new Error(`Unexpected dependency ${name}`)
    },
    module: moduleStub, __dirname: path.join(__dirname, '..'),
    console: { log() {} }, process: { env: {}, exit() {} },
  })
  vm.runInContext(fs.readFileSync(path.join(__dirname, '..', 'verify.cjs'), 'utf8'), context)
  assert.throws(() => vm.runInContext('runAll()', context), /interrupted gate probe/)
  assert.equal(launches, 2)
  assert.ok([...files.keys()].some((file) => path.basename(file) === '1-check-bridge-桥通道.txt'))
  assert.equal(files.has(verdict), false, '本轮未完成时必须无结论表，不能配上上一轮的结论')
  assert.equal(files.has(journal), false, '即使第 13 项没开跑，也不能把上轮逐文件回执误认为本轮进度')
})

test('日志留底文件名可复原（archive-evidence 的前置：verdict.txt + logs/ 成对在场）', () => {
  assert.equal(slug('check-app 整壳装载'), 'check-app-整壳装载')
  assert.equal(slug('shot-app-full 全帧表'), 'shot-app-full-全帧表')
  // Windows 非法字符替换，否则写文件直接抛（一轮闸门半路塌比少一份留底更糟）
  assert.equal(slug('a<b>:c"d|e/f\\g?h*i'), 'a_b__c_d_e_f_g_h_i')
})
