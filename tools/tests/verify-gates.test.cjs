// tools/verify.cjs 判据的行为探针：闸门自己也得证明「红得起来」。
//
// 为什么不是只跑一遍全绿就算完：`--shot-app-full` / `--shot-vline` 失败时**退出码仍是 0**
// （见 verify.cjs 头注），若闸门只在绿色日志上验过，一次「打印塌了但 exit 照旧 0」的
// 故障会被当成一次通过——与 A.26b「静态锁必须配行为探针」是同一类坑。
// 下面的绿色/红色样本是从真机日志里逐字摘的（红样 = menu_sub 塌帧那一轮）。
const assert = require('node:assert/strict')
const test = require('node:test')
const path = require('path')

const { exitOnly, gateShotAppFull, gateShotVline, gateShotUi, steps, slug } = require(path.join(__dirname, '..', 'verify.cjs'))

const res = (status, out = '') => ({ status, out, error: undefined, secs: 0 })

const APP_FULL_GREEN = [
  "shot-app: sif_typed PASS（宿主/JS/paint 三端一致）",
  'shot-app: sif-typed saved=target/verify/app-full/app-sif-typed.png assert=PASS',
  'shot-app: settings_scrolled PASS（滚到内容底且末组尾部可见）',
  'shot-app: settings-scrolled saved=target/verify/app-full/app-settings-scrolled.png assert=PASS',
  'shot-app: done saved=target/verify/app-full/app-done.png assert=PASS',
  'shot-app: done fails=0 chrome_diag={"mode":"app-full","acts":0,"outbound":0,"listeners":1,"msgOpen":false,"error":"","warn":""} overlay_diag= PASS(app-full 帧表全绿)',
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

test('shot-vline：两条 verdict 逐条点名，缺一条即红', () => {
  const green = [
    'shot-vline: frame0=a.png frame1=b.png btn_id=4 geometry=960x560->960x560',
    'shot-vline: diff_px=26468 max_delta=246.00 PASS(点击回流生效)',
    'shot-vline: img_box=Some((456.0, 291.0, 48.0, 48.0)) img_px=Some([255, 0, 0, 255]) PASS(img 解码像素上屏)',
    'shot-vline: tree_alive=6',
  ].join('\n')
  assert.equal(gateShotVline(green, res(0)).ok, true)
  assert.equal(
    gateShotVline(green.replace('PASS(img 解码像素上屏)', 'FAIL(img 未上屏)'), res(0)).ok,
    false,
    'FAIL( 换掉 PASS( 必须翻红（退出码同样是 0）',
  )
  assert.equal(gateShotVline(green.split('\n').slice(0, 2).join('\n'), res(0)).ok, false)
  assert.equal(gateShotVline('', res(0)).ok, false)
})

test('shot-ui：终态行 ALL PASS 与场景 FAIL 行并存时判红', () => {
  const green = [
    'shot-mbox: node_assert=truetruetrue pixel=true diag=true PASS(MessageBox 闭环)',
    'shot-banner: node_assert=truetrue pixel=true diag=true PASS(RecoveryBanner 闭环)',
    'shot-fileicon: node_assert=truetrue pixel=true diag=true PASS(FileIcon 属性/回退/像素闭环)',
    'shot-about: mount=true busy=true tick=true done=true close=true unmount=true pixel=true diag=true PASS(AboutDialog 生命周期/回包闭环)',
    'shot-ui: scenes=[mbox,banner,fileicon,about] failed=[] ALL PASS',
  ].join('\n')
  assert.equal(gateShotUi(green, res(0)).ok, true)
  assert.equal(gateShotUi(green.replace('failed=[] ALL PASS', 'failed=[about] FAIL'), res(1)).ok, false)
  assert.equal(
    gateShotUi(
      green.replace('PASS(AboutDialog 生命周期/回包闭环)', 'FAIL(AboutDialog 生命周期/回包闭环)'),
      res(0),
    ).ok,
    false,
    '场景行塌了而终态行仍说 ALL PASS —— 两处都要读',
  )
})

test('闸门表：装载预检五档走工具壳，check-ui 档不再回来', () => {
  const names = steps.map((s) => s.name)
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

test('日志留底文件名可复原（archive-evidence 的前置：verdict.txt + logs/ 成对在场）', () => {
  assert.equal(slug('check-app 整壳装载'), 'check-app-整壳装载')
  assert.equal(slug('shot-app-full 全帧表'), 'shot-app-full-全帧表')
  // Windows 非法字符替换，否则写文件直接抛（一轮闸门半路塌比少一份留底更糟）
  assert.equal(slug('a<b>:c"d|e/f\\g?h*i'), 'a_b__c_d_e_f_g_h_i')
})
