// node 侧组件场景预检（cargo build 前跑）：ui-bundle.cjs 在 V8 下先跑通
// 装载 → 渲染 → tap → 响应式更新 闭环，失败即定位到 JS 侧（QuickJS 腿只差
// 引擎差异，Rust 侧 --shot-ui 才是权威冒烟）。
//
// 运行：node tools/check-ui.cjs（Node 22+；需先 node tools/build-ui.cjs）
//
// 与 Rust 侧同口径的轻量镜像：从 ops 串提取元素文本（s op）与 onClick 槽
// （p op），断言文案 3→0 个文件；tap 后微任务须显式 await（V8 不自动泵）。

const path = require('path')
const OPS = '\x1e'
const F = '\x1f'

const BUNDLE = path.join(__dirname, '..', 'ui-bundle.cjs')

/** 每次装载一个全新模块实例（Rust 每场景独立 QuickJS runtime 的 node 镜像：
 * require.cache 清掉 → 全新全局/模块状态，间隔两场景） */
function loadVline() {
  delete require.cache[require.resolve(BUNDLE)]
  require(BUNDLE)
  return globalThis.VLINE
}

/** s op 的文本集（setElementText/setText 统一口径） */
function textsOf(raw) {
  return raw
    .split(OPS)
    .filter((o) => o.startsWith('s' + F))
    .map((o) => o.split(F)[2])
}

/** 可点节点按文本定位（Rust `clickable_by_text` 的镜像）：id → 元素文本
 * （s op = setElementText）+ 可点判定（p op 的 'on'* 键）。按钮文本与
 * onClick 键都能从同一 ops 串还原。 */
function clickableIdByText(raw, text) {
  const texts = new Map()
  const clickable = new Set()
  for (const o of raw.split(OPS)) {
    const f = o.split(F)
    if (f[0] === 's' && f.length >= 3) texts.set(f[1], f[2])
    else if (f[0] === 'p' && f[2] && f[2].startsWith('on')) clickable.add(f[1])
  }
  for (const id of clickable) if (texts.get(id) === text) return Number(id)
  return null
}

const tick = () => new Promise((r) => setTimeout(r, 0))

async function main() {
  let pass = true
  const fail = (m) => { pass = false; console.log('  FAIL ' + m) }

  // —— MessageBox 场景（批次 1 回归）——
  console.log('== MessageBox ==')
  {
    const V = loadVline()
    V.mount('MessageBox')
    const off = V.take()
    if (clickableIdByText(off, '确定') !== null) fail('未开弹窗不应有确定按钮')
    V.openConfirm()
    await tick()
    const raw1 = V.take()
    const t1 = textsOf(raw1)
    if (!t1.includes('确定要删除所选文件吗？')) fail('开窗消息缺失')
    if (!t1.includes('确定') || !t1.includes('取消')) fail('按钮文本缺失')
    const okId = clickableIdByText(raw1, '确定') // 按钮文本精确匹配（Rust 同口径）
    const cancelId = clickableIdByText(raw1, '取消')
    if (okId === null || cancelId === null) fail('确定/取消按钮定位失败')
    const n = V.tap(okId)
    await tick()
    const raw2 = V.take()
    const d = JSON.parse(V.diag())
    if (d.open !== false) fail('关闭后 open 仍为 true')
    if (textsOf(raw2).includes('确定要删除所选文件吗？')) fail('关闭后消息仍在')
    if (n === 0) fail('tap 未触发 handler')
    if (d.error || d.warn) fail('渲染期错误: ' + JSON.stringify({ error: d.error, warn: d.warn }))
    console.log(`  ok: tap=${okId} handlers=${n} texts=${t1.length}->${textsOf(raw2).length} diag.open=${d.open} error/warn 空`)
  }

  // —— RecoveryBanner 场景（批次 2：pinia 真实 store 驱动响应式更新）——
  console.log('== RecoveryBanner ==')
  {
    const V = loadVline()
    V.mount('RecoveryBanner')
    await tick()
    const raw0 = V.take()
    // —— 同一 raw0 提取文本与 onClick id ——
    const t0 = textsOf(raw0)
    const recoverId = clickableIdByText(raw0, '逐个恢复')
    const dismissId = clickableIdByText(raw0, '忽略并清除')
    if (!t0.some((t) => t.includes('3 个文件'))) fail('预置 3 条候选文案缺失')
    if (recoverId === null) fail('恢复按钮定位失败')
    if (dismissId === null) fail('忽略按钮定位失败')

    // tap 忽略并清除
    const handlers = V.tap(dismissId)
    await tick()
    const raw1 = V.take()
    const t1 = textsOf(raw1)
    const d = JSON.parse(V.diag())
    if (!t1.some((t) => t.includes('0 个文件'))) fail('点击后文案未变 0 个文件')
    if (t1.some((t) => t.includes('3 个文件'))) fail('3 个文件文案残留')
    if (handlers === 0) fail('tap 未触发 handler')
    if (d.component !== 'RecoveryBanner') fail('diag 组件名不对: ' + d.component)
    if (d.error || d.warn) fail('渲染期错误: ' + JSON.stringify({ error: d.error, warn: d.warn }))
    console.log(`  ok: tap=${dismissId} handlers=${handlers} texts 3->0 diag.component=${d.component} error/warn 空`)
  }

  console.log(pass ? 'check-ui: ALL PASS' : 'check-ui: FAIL')
  process.exit(pass ? 0 : 1)
}

main().catch((e) => {
  console.error('check-ui: 异常', e)
  process.exit(1)
})