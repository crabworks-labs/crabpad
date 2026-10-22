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

/** 首个指定 tag 的节点 id（Rust `find_by_tag` 的镜像） */
function byTag(raw, tag) {
  for (const o of raw.split(OPS)) {
    const f = o.split(F)
    if (f[0] === 'c' && f[2] === tag) return Number(f[1])
  }
  return null
}

/** 节点非样式属性表（p op；on* 除外——on* 是 handler 槽不是属性） */
function propsOf(raw, id) {
  const m = new Map()
  for (const o of raw.split(OPS)) {
    const f = o.split(F)
    if (f[0] === 'p' && Number(f[1]) === id && !f[2].startsWith('on')) m.set(f[2], f[3])
  }
  return m
}

/** 节点样式表（y op） */
function styleOf(raw, id) {
  const m = new Map()
  for (const o of raw.split(OPS)) {
    const f = o.split(F)
    if (f[0] === 'y' && Number(f[1]) === id) m.set(f[2], f[3])
  }
  return m
}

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

  // —— FileIcon 场景（v-html 内联 SVG + props 注入 + 响应式 setProps）——
  console.log('== FileIcon ==')
  {
    const V = loadVline()
    V.mount('FileIcon', JSON.stringify({ name: 'main.ts', size: 16 }))
    await tick()
    const raw0 = V.take()
    const id0 = byTag(raw0, 'svg')
    if (id0 === null) fail('svg 节点未找到')
    if (id0 !== null) {
      const p0 = propsOf(raw0, id0)
      const s0 = styleOf(raw0, id0)
      if (p0.get('viewBox') !== '0 0 24 24') fail('viewBox 缺失: ' + p0.get('viewBox'))
      if (p0.get('stroke-width') !== '2') fail('stroke-width 缺失')
      if (p0.get('class') !== 'file-icon') fail('class 缺失')
      const ih = p0.get('innerHTML')
      if (!ih || !ih.includes('M10 12.5')) fail('innerHTML 缺 fileCode 独有 path M10 12.5: ' + (ih || ''))
      if (s0.get('color') !== '#61afef') fail('ts 色不对: ' + s0.get('color'))
    }
    // setProps 换扩展名 → README（默认 file 灰）
    // 注：raw1 是增量 ops，svg 节点已在 mount 时创建 → delta 只有 p(patchProp)
    // 和 y(styleProp) 动作，没有 c。不能用 byTag 查 delta；svg 的 id 在 mount
    // 里已由 byTag 解析（id0，实测 = 5：Vue 先建文本/注释锚点），setProps
    // patch 同一节点 → 直接对该 id 读 props delta + 确认未移除。
    V.setProps(JSON.stringify({ name: 'README' }))
    await tick()
    const raw1 = V.take()
    if (raw1.includes(`r${F}${id0}`)) fail('setProps 不应移除 svg 节点')
    const p1 = propsOf(raw1, id0)
    const s1 = styleOf(raw1, id0)
    const ih1 = p1.get('innerHTML')
    if (!ih1 || !ih1.includes('M14 2v5')) fail('默认 file glyph 缺 M14 2v5')
    if (ih1.includes('M10 12.5')) fail('fileCode path 残留: ' + ih1)
    if (s1.get('color') !== '#6d8086') fail('fallback 色不对: ' + s1.get('color'))
    const d = JSON.parse(V.diag())
    if (d.component !== 'FileIcon') fail('diag 组件名: ' + d.component)
    if (d.error || d.warn) fail('渲染期错误: ' + JSON.stringify(d))
    console.log(`  ok: svg=${id0} ts_path ok fallback_ops=${raw1.length} innerHTML diff OK diag=${d.component} error/warn 空`)
  }

  // —— AboutDialog 场景（生命周期/计时器/数字格式化/桥发命令/关闭）——
  console.log('== AboutDialog ==')
  {
    const V = loadVline()
    V.mount('AboutDialog')
    await tick()
    const raw0 = V.take()
    const t0 = textsOf(raw0)
    const d0 = JSON.parse(V.diag())
    const checkText = (list, needle) => { if (!list.some(t => t === needle)) fail('缺少: ' + needle) }
    checkText(t0, '关于 CrabPad')
    checkText(t0, 'CrabPad 1.0.0')
    checkText(t0, '内存占用（实时刷新）')
    checkText(t0, '读取中…')
    checkText(t0, '释放内存')
    checkText(t0, '清理缓存…')
    checkText(t0, '关闭')
    if (d0.timers.setInterval !== 1) fail('setInterval 未计入: ' + JSON.stringify(d0.timers))
    if (d0.scene.aboutOpen !== true) fail('aboutOpen 应为 true: ' + JSON.stringify(d0.scene))
    if (d0.scene.releaseBusy !== false) fail('初态 releaseBusy 应为 false')
    if (d0.scene.memLoaded !== false) fail('初态 memLoaded false')
    const releaseId = clickableIdByText(raw0, '释放内存')
    if (releaseId === null) fail('释放内存按钮未找到')

    // tap 释放内存 → releaseBusy
    const handlers = V.tap(releaseId)
    await tick()
    const raw1 = V.take()
    const d1 = JSON.parse(V.diag())
    if (handlers === 0) fail('tap 释放内存未触发')
    // 按钮 disabled 属性验证（节点仍在的老 id；如果 nodeId 不变则直接从 raw1 读 props）
    const btnProps = propsOf(raw1, releaseId)
    if (btnProps.get('disabled') !== 'true') fail('释放内存按钮 disabled 未变 true')
    if (d1.scene.releaseBusy !== true) fail('releaseBusy 未转 true')

    // memTick → 数字快照
    V.memTick()
    await tick()
    const raw2 = V.take()
    const t2 = textsOf(raw2)
    checkText(t2, '117.7 MB')
    checkText(t2, '223.7 MB')
    checkText(t2, '329.7 MB')
    checkText(t2, '435.6 MB')
    checkText(t2, '447.4 MB')
    checkText(t2, '659.3 MB')
    checkText(t2, '界面引擎（3 个进程）')
    if (t2.some(t => t === '读取中…')) fail('读取中… 仍残留')

    // memReleaseDone → 新数字 + 解禁
    V.memReleaseDone()
    await tick()
    const raw3 = V.take()
    const t3 = textsOf(raw3)
    const d3 = JSON.parse(V.diag())
    checkText(t3, '94.2 MB')
    checkText(t3, '189.6 MB')
    checkText(t3, '284.9 MB')
    checkText(t3, '380.3 MB')
    checkText(t3, '379.1 MB')
    checkText(t3, '569.8 MB')
    if (d3.scene.releaseBusy !== false) fail('releaseBusy 未复位')

    // 关闭 + 卸载
    const closeId = clickableIdByText(raw0, '关闭')
    if (closeId === null) fail('关闭按钮未找到')
    const closeN = V.tap(closeId)
    await tick()
    const dc = JSON.parse(V.diag())
    if (dc.scene.aboutOpen !== false) fail('关闭后 aboutOpen 应为 false: ' + JSON.stringify(dc.scene))
    if (closeN === 0) fail('关闭按钮 tap 无响应')
    V.unmount()
    const du = JSON.parse(V.diag())
    if (du.timers.clearInterval !== 1) fail('unmount 后 clearInterval 未计入: ' + JSON.stringify(du.timers))
    if (d0.component !== 'AboutDialog') fail('diag 组件名: ' + d0.component)
    if (d0.error || d0.warn) fail('mount 期错误: ' + JSON.stringify(d0))
    if (d1.error || d1.warn) fail('tap 期错误: ' + JSON.stringify(d1))
    if (d3.error || d3.warn) fail('回包期错误: ' + JSON.stringify(d3))
    if (du.error || du.warn) fail('unmount 期错误: ' + JSON.stringify(du))
    console.log(`  ok: texts=${t0.length} release=${releaseId} mem=117.7/...+ close=${closeId} timers=SI${d0.timers.setInterval}/CI${du.timers.clearInterval} error/warn 空`)
  }

  console.log(pass ? 'check-ui: ALL PASS' : 'check-ui: FAIL')
  process.exit(pass ? 0 : 1)
}

main().catch((e) => {
  console.error('check-ui: 异常', e)
  process.exit(1)
})