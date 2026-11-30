// 跨引擎保真对照：native-ui（V 线）与官方 Browser Use 采集的真实浏览器
// 渲染同一份组件源——同一不变量集施加在两侧截图上，两侧都过 = native-ui 展示
// 与 web 端一致。这是「展示不变样」的行为判据：不变量全部来自 CSS 常量
// （styles.css / naive 主题表），不是从某一侧截图抄的阈值。
//
// 判据设计（与仓库闸门纪律同源）：
//   · FAIL 自带归因——每条不变量打印两侧实测值与期望带；
//   · 几何不变量（bbox）除双侧各过各的带，还要求两侧实测框逐轴差 ≤ Δparity，
//     这才是「两侧一致」的直接断言；
//   · 缺件照记 FAIL（缺 exe / 缺官方浏览器采集结果都不静默绿）。
//
// 能力边界（写在输出里）：文字字形的光栅跨引擎必然不同（cosmic-text vs
// DirectWrite），不变量只取色块/容器几何/文字亮像素带，不做逐像素 diff。
//
// 运行：node packages/crabpad-sdk/crabpad/reference/check-webref.cjs --browser-results <本轮结果>
//   --skip-build  兼容旧调用；导入模式本就不重打，缺采集仍拒绝。
//   --prepare-browser target/<新空目录> --base-url http://127.0.0.1:8765/
//     重建并冻结待采页面；不启动浏览器，不生成采集结果。
//   --browser-results target/<采集目录>/browser-results.json
//     导入官方 Browser Use 的真实 PNG/视口/就绪状态；也可设 CRABPAD_WEBREF_BROWSER_RESULTS。
//     严格验证全部六帧后，在本轮新目录重新出 native 图；拒绝借用旧 PNG 或只看 exit=0。
//   字段与采集边界见 packages/crabpad-sdk/crabpad/reference/webref/BROWSER-CAPTURE.md。

const { spawnSync } = require('child_process')
const fs = require('fs')
const path = require('path')
const { decodePng, prepareBrowserCapture, readBrowserResults, requireOpaque } = require('../lib/webref-browser-results.cjs')
const { gateShotUi } = require('../lib/shot-gates.cjs')

const ROOT = path.resolve(__dirname, '../../../..')
const TARGET = path.resolve(ROOT, process.env.CARGO_TARGET_DIR || 'target')
const WEBREF_DIR = path.join(TARGET, 'webref')
const NATIVE_EXE = path.join(TARGET, 'release', 'crabpad.exe')

// PNG parsing is shared with the fail-closed capture importer.

// —— 不变量原语（两侧同一实现） ——
const preds = {
  blue: (r, g, b) => b > r + 40 && b > 120, // scene_fileicon 同判据：TS 蓝 #61afef
  gray: (r, g, b) => b > r && b - r <= 40 && r > 80 && r < 140, // 默认灰 #6d8086
  bright: (r, g, b) => r > 190 && g > 190 && b > 190, // dark 主题亮字（naive dark --n-text-color ≈ rgba(255,255,255,.9)）
}
function matchFn(inv) {
  if (inv.kind === 'pred' || inv.kind === 'predBbox') {
    const f = preds[inv.pred]
    return (r, g, b) => f(r, g, b)
  }
  const [R, G, B] = inv.rgb
  const tol = inv.tol
  return (r, g, b) => Math.abs(r - R) <= tol && Math.abs(g - G) <= tol && Math.abs(b - B) <= tol
}

function countMatches(img, match) {
  const { w, h, ch, px } = img
  let n = 0
  for (let i = 0; i < w * h; i++) {
    if (match(px[i * ch], px[i * ch + 1], px[i * ch + 2])) n++
  }
  return n
}

function bboxMatches(img, match) {
  const { w, h, ch, px } = img
  let x0 = Infinity, y0 = Infinity, x1 = -1, y1 = -1
  for (let y = 0; y < h; y++) {
    for (let x = 0; x < w; x++) {
      const i = (y * w + x) * ch
      if (match(px[i], px[i + 1], px[i + 2])) {
        if (x < x0) x0 = x
        if (x > x1) x1 = x
        if (y < y0) y0 = y
        if (y > y1) y1 = y
      }
    }
  }
  if (x1 < 0) return null
  return { x: x0, y: y0, w: x1 - x0 + 1, h: y1 - y0 + 1 }
}

/** 亮文字像素计数（区域内）：三通道全 > 200 视为文字/图标着墨 */
function textBand(img, region) {
  const { w, ch, px } = img
  const x0 = Math.max(0, region.x), y0 = Math.max(0, region.y)
  const x1 = Math.min(w - 1, region.x + region.w - 1)
  const y1 = Math.min(img.h - 1, region.y + region.h - 1)
  let n = 0
  for (let y = y0; y <= y1; y++) {
    for (let x = x0; x <= x1; x++) {
      const i = (y * w + x) * ch
      if (px[i] > 200 && px[i + 1] > 200 && px[i + 2] > 200) n++
    }
  }
  return n
}

function pixelAt(img, x, y) {
  const i = (y * img.w + x) * img.ch
  return [img.px[i], img.px[i + 1], img.px[i + 2]]
}

// —— 不变量表：值全部来自 CSS/主题常量（styles.css / naive light 主题） ——
//   danger #d03050 = naive errorColor；卡片 #252528 = :root[data-theme=dark] --surface；
//   横幅 #fff3cd = .recovery-banner background；glyph 蓝/灰 = FileIcon 内联 SVG 色。
const SHOTS = [
  {
    scene: 'mbox', frame: 1, nativeFile: 'ui-1.png',
    invariants: [
      { name: 'danger 按钮色块 ≥300px（#d03050±14）', kind: 'count', rgb: [208, 48, 80], tol: 14, min: 300 },
      { name: '卡片盒宽=400（#252528±3）', kind: 'bbox', rgb: [37, 37, 40], tol: 3, w: [392, 408], x: [270, 290], y: [64, 96] },
      { name: '遮罩压暗背景（0.36 黑罩叠 --chrome #1e1e20）', kind: 'darkerAt', at: [5, 5], base: [30, 30, 32], by: 8 },
    ],
  },
  {
    scene: 'banner', frame: 0, nativeFile: 'ui-banner-0.png',
    invariants: [
      { name: '横幅底色带 ≥20000px（#fff3cd±10）', kind: 'count', rgb: [255, 243, 205], tol: 10, min: 20000 },
      { name: '横幅贴顶（bbox y∈[0,8] 高∈[26,48]）', kind: 'bbox', rgb: [255, 243, 205], tol: 10, y: [0, 8], h: [26, 48] },
    ],
  },
  {
    scene: 'about', frame: 2, nativeFile: 'ui-about-2.png',
    invariants: [
      { name: '弹窗盒宽=460（#252528±3）', kind: 'bbox', rgb: [37, 37, 40], tol: 3, w: [452, 468], y: [64, 96] },
      { name: '数字表格文字带 ≥1500px（卡内亮像素）', kind: 'textBandInCard', min: 1500 },
    ],
  },
  {
    scene: 'fileicon', frame: 0, nativeFile: 'ui-fileicon-0.png',
    invariants: [
      { name: 'TS 蓝 glyph ≥30px（#61afef 族）', kind: 'pred', pred: 'blue', min: 30 },
    ],
  },
  {
    scene: 'fileicon', frame: 1, nativeFile: 'ui-fileicon-1.png',
    invariants: [
      { name: '默认灰 glyph ≥20px（#6d8086 族）', kind: 'pred', pred: 'gray', min: 20 },
      { name: '蓝 glyph 消失（<5px）', kind: 'pred', pred: 'blue', max: 5 },
    ],
  },
  {
    scene: 'select', frame: 0, nativeFile: 'ui-naiveselect-0.png',
    invariants: [
      { name: '选中标签亮字带 ≥60px（dark 主题）', kind: 'pred', pred: 'bright', min: 60 },
      { name: '选择器几何 parity（亮字 bbox）', kind: 'predBbox', pred: 'bright', min: 60 },
    ],
  },
]

// 两侧几何差容忍：x/y/w 是 CSS 驱动的轴（固定宽/锚定/居中），跨引擎必须一致；
// h 是内容驱动（文字行高随光栅器差），单独放宽——这是工具头注「不做逐像素
// diff」边界在几何轴上的落实，不是放松到没有判据
const PARITY_DELTA = 12
const PARITY_DELTA_H = 24

function evalInvariant(img, inv) {
  if (inv.kind === 'darkerAt') {
    const [x, y] = inv.at
    const [r, g, b] = pixelAt(img, x, y)
    const ok = r <= inv.base[0] - inv.by && g <= inv.base[1] - inv.by
    return { ok, detail: `rgb(${r},${g},${b}) 期望 ≤(${inv.base[0] - inv.by},${inv.base[1] - inv.by})` }
  }
  if (inv.kind === 'textBandInCard') {
    // 卡片色带定位 + 卡内亮像素计数（不用 matchFn 的色匹配）
    const match = matchFn({ kind: 'count', rgb: inv.rgb ?? [37, 37, 40], tol: inv.tol ?? 3 })
    const box = bboxMatches(img, match)
    if (!box) return { ok: false, detail: '无匹配像素（找不到卡片盒）', box: null, count: 0 }
    const n = textBand(img, { x: box.x + 4, y: box.y + 4, w: box.w - 8, h: box.h - 8 })
    const within = !inv.w || (box.w >= inv.w[0] && box.w <= inv.w[1])
    return {
      ok: within && n >= inv.min,
      detail: `盒(${box.x},${box.y},${box.w}×${box.h}) 文字带=${n}${n >= inv.min ? '≥' : '<'}${inv.min}`,
      box,
      count: n,
    }
  }
  const match = matchFn(inv)
  if (inv.kind === 'count') {
    const n = countMatches(img, match)
    return { ok: n >= inv.min, detail: `count=${n} 期望 ≥${inv.min}` }
  }
  if (inv.kind === 'pred') {
    const n = countMatches(img, match)
    return { ok: n >= (inv.min ?? 0) && n <= (inv.max ?? Infinity), detail: `count=${n} 期望 [${inv.min ?? 0}, ${inv.max ?? '∞'}]` }
  }
  if (inv.kind === 'predBbox') {
    // 谓词命中区的 bbox（用于「文字位置/几何跨引擎一致」的 parity 断言）
    const n = countMatches(img, match)
    if (n < (inv.min ?? 0)) return { ok: false, detail: `count=${n} < ${inv.min}`, box: null }
    const box = bboxMatches(img, match)
    if (!box) return { ok: false, detail: `count=${n} 但无 bbox`, box: null }
    return { ok: true, detail: `盒(${box.x},${box.y},${box.w}×${box.h}) count=${n}`, box }
  }
  if (inv.kind === 'bbox') {
    const box = bboxMatches(img, match)
    if (!box) return { ok: false, detail: '无匹配像素', box: null }
    const within =
      (!inv.w || (box.w >= inv.w[0] && box.w <= inv.w[1])) &&
      (!inv.x || (box.x >= inv.x[0] && box.x <= inv.x[1])) &&
      (!inv.y || (box.y >= inv.y[0] && box.y <= inv.y[1])) &&
      (!inv.h || (box.h >= inv.h[0] && box.h <= inv.h[1]))
    return { ok: within, detail: `盒(${box.x},${box.y},${box.w}×${box.h})`, box }
  }
  throw new Error('未知不变量 kind: ' + inv.kind)
}

// —— 主流程 ——
function main(argv = process.argv.slice(2), { log: line = console.log } = {}) {
  let skipBuild = false, importFile = process.env.CRABPAD_WEBREF_BROWSER_RESULTS || '', captureRoot, baseUrl
  const seen = new Set()
  try {
    for (let index = 0; index < argv.length; index++) {
      const arg = argv[index]
      if (seen.has(arg)) throw new Error(`Duplicate argument: ${arg}`)
      seen.add(arg)
      if (arg === '--skip-build') { skipBuild = true; continue }
      if (!['--browser-results', '--prepare-browser', '--base-url'].includes(arg)) throw new Error(`Unknown argument: ${arg}`)
      const value = argv[++index]
      if (!value || value.startsWith('--')) throw new Error(`Missing value: ${arg}`)
      if (arg === '--browser-results') importFile = value
      else if (arg === '--prepare-browser') captureRoot = value
      else baseUrl = value
    }
    if (captureRoot) {
      if (importFile || skipBuild) throw new Error('Preparation cannot be combined with import/skip-build')
      const manifest = prepareBrowserCapture({ root: ROOT, captureRoot, baseUrl })
      line(`webref capture prepared: ${manifest.captureRoot}`)
      line(`runId=${manifest.runId} sourceHash=${manifest.sourceHash} browserSourceHash=${manifest.browserSourceHash} browserBuildHash=${manifest.browserBuildHash}`)
      line('NOT_RUN: 用官方 Browser Use 采集真实视口、DPR、就绪页面与PNG；准备清单不是保真结论。')
      return 0
    }
    if (baseUrl) throw new Error('--base-url requires --prepare-browser')
    return runComparison({ importFile, line })
  } catch (error) {
    line(`FAIL ${importFile ? 'Browser results' : 'webref'}: ${error.message}`)
    line('verdict: FAIL')
    return 1
  }
}

function runComparison({ importFile, line }) {
  line('=== webref：native-ui vs web 端跨引擎保真对照 ===')
  if (!importFile) {
    line('FAIL 前置: 缺少 --browser-results；先 --prepare-browser，再用官方 Browser Use 采集完整六帧。不会从 shell 启动浏览器。')
    line('verdict: FAIL')
    return 1
  }
  // Missing or invalid imports never fall back to a browser/native process.
  const imported = readBrowserResults(importFile, { root: ROOT, webrefDir: WEBREF_DIR })
  if (!fs.existsSync(NATIVE_EXE)) {
    line(`FAIL 前置: 缺 crabpad.exe（先 cargo build --release）: ${NATIVE_EXE}`)
    line('verdict: FAIL')
    return 1
  }
  line(`browser provenance=${JSON.stringify(imported.provenance)}`)
  line(`manifestHash=${imported.manifestHash} resultsHash=${imported.fileHash} sourceHash=${imported.sourceHash} browserSourceHash=${imported.browserSourceHash} browserBuildHash=${imported.browserBuildHash}`)
  line('边界：此项为声明来源的导入采集；DPR 1.5/2 未验证，自动采集未执行，干净机器未验证。哈希不是来源认证。')

  const nativeDir = fs.mkdtempSync(path.join(WEBREF_DIR, 'native-'))
  line(`-- native 截图（crabpad.exe --shot-ui） output=${nativeDir}`)
  const nat = spawnSync(NATIVE_EXE, ['--shot-ui', path.join(nativeDir, 'ui')], { encoding: 'utf8', timeout: 120000, maxBuffer: 16 * 1024 * 1024 })
  fs.writeFileSync(path.join(nativeDir, 'stdout.txt'), nat.stdout || '', { flag: 'wx' })
  fs.writeFileSync(path.join(nativeDir, 'stderr.txt'), nat.stderr || '', { flag: 'wx' })
  const gate = gateShotUi(`${nat.stdout || ''}\n${nat.stderr || ''}`, nat)
  line(`native: ${gate.detail}`)
  if (!gate.ok) {
    line(`FAIL native: --shot-ui ${gate.detail} err=${nat.error || ''}`)
    for (const detail of gate.badLines) line(`  ${detail}`)
    line('verdict: FAIL')
    return 1
  }

  const { pass, fail } = compareCaptures({ nativeDir, browserImages: imported.images, log: line })
  line(`总计: 不变量 ${pass + fail} 条 / 通过 ${pass} / 失败 ${fail}`)
  if (fail > 0) {
    line('verdict: FAIL（见上；native=V 线渲染，web=同一组件源的浏览器参照）')
    return 1
  }
  line('verdict: PASS（native-ui 展示与 web 端一致）')
  return 0
}

function compareCaptures({ nativeDir, browserImages, log: line = console.log }) {
  let pass = 0, fail = 0
  for (const shot of SHOTS) {
    let nat, web
    try {
      nat = requireOpaque(decodePng(path.join(nativeDir, shot.nativeFile)), `native ${shot.scene}#${shot.frame}`)
      web = browserImages.get(`${shot.scene}#${shot.frame}`)
      if (!web || nat.w !== 960 || nat.h !== 560 || web.w !== 960 || web.h !== 560) throw new Error(`尺寸必须为960x560，native=${nat.w}x${nat.h} web=${web?.w}x${web?.h}`)
      requireOpaque(web, `web ${shot.scene}#${shot.frame}`)
    } catch (error) {
      for (const inv of shot.invariants) {
        line(`FAIL ${shot.scene}#${shot.frame} ${inv.name}: ${error.message}`)
        fail++
      }
      continue
    }
    for (const inv of shot.invariants) {
      const a = evalInvariant(nat, inv)
      const b = evalInvariant(web, inv)
      let parity = ''
      let parityOk = true
      if (inv.kind === 'bbox' || inv.kind === 'textBandInCard' || inv.kind === 'predBbox') {
        if (a.box && b.box) {
          const dx = Math.abs(a.box.x - b.box.x), dy = Math.abs(a.box.y - b.box.y)
          const dw = Math.abs(a.box.w - b.box.w), dh = Math.abs(a.box.h - b.box.h)
          parityOk = dx <= PARITY_DELTA && dy <= PARITY_DELTA && dw <= PARITY_DELTA && dh <= PARITY_DELTA_H
          parity = ` parityΔ(x,y,w,h)=(${dx},${dy},${dw},${dh})≤(${PARITY_DELTA},${PARITY_DELTA},${PARITY_DELTA},${PARITY_DELTA_H})`
        } else { parityOk = false; parity = ' parity=缺一侧盒' }
      }
      const ok = a.ok && b.ok && parityOk
      if (ok) pass++
      else fail++
      line(`${ok ? 'PASS' : 'FAIL'} ${shot.scene}#${shot.frame} ${inv.name}\n` +
        `      native ${a.detail}\n      web    ${b.detail}${parity}`)
    }
  }
  return { pass, fail }
}

module.exports = { decodePng, SHOTS, main, compareCaptures }
if (require.main === module) process.exitCode = main()
