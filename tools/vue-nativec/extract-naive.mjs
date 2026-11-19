// Naive UI 样式烘焙：构建期把组件 CSS 提取成原生规则表 `crates/crabpad-runtime/src/vline/native-naive.tbl`。
//
// 为什么这样做（与「运行时挂样式」的取舍）：
//   naive 的样式由 css-render 在组件 mount 时写 <style> 标签，依赖 document。
//   QuickJS 没有 DOM，运行期挂载必然失败；但 css-render 的 SSR 分支
//   （`mount({ssr: adapter})`）只把 CSS 字符串交给 adapter、**不碰 document**。
//   于是「用原版 naive 组件 + 样式在构建期烘成原生表」成立：运行时零 CSS 注入，
//   组件仍按原版 CSS 变量（--n-*）出样式，原生引擎按元素级变量级联求值。
//
// 用法：node tools/vue-nativec/extract-naive.mjs [repoRoot] [--out-root <目录>] [--tools <crabpad-tools>]
//   repoRoot 提供 ui/node_modules/naive-ui 与 Style::apply 源码，默认本仓库根。
//   默认从 repoRoot/target/release 取工具；先 cargo build --offline --release --bin crabpad-tools。
//   CSS 解析复用在场 Rust styles：逐组件 CSS 写 target 下新 scratch 的 SFC 输入，
//   一次调用 styles，再按 JSON 来源回分组件；不另养一份 JS parser。
//   --out-root（或 CRABPAD_OUT_ROOT）只改最终表与报告的根，可在 target 内双次再生对账。
//
// 产物：
//   crates/crabpad-runtime/src/vline/native-naive.tbl（Rust include_str! 消费）
//   target/native-naive.json（逐组件字节/规则/缺口报告，排查用，不入库）
import fs from 'node:fs'
import path from 'node:path'
import { fileURLToPath, pathToFileURL } from 'node:url'
import { spawnSync } from 'node:child_process'
import { ruleFields, hasPseudoElement } from './tbl.mjs'
import { lowerRadioDecoration } from './radio-decoration.mjs'

const here = path.dirname(fileURLToPath(import.meta.url))
const scriptRoot = path.resolve(here, '..', '..')
const positional = []
const options = {}
for (let i = 2; i < process.argv.length; i++) {
  const arg = process.argv[i]
  if (arg === '--out-root' || arg === '--tools') {
    const value = process.argv[++i]
    if (!value || value.startsWith('--')) throw new Error(`${arg} 缺少路径`)
    options[arg] = value
  } else if (arg.startsWith('--') || positional.length) {
    throw new Error(`未知参数: ${arg}`)
  } else {
    positional.push(arg)
  }
}
// 源根和输出根分开：scratch 只装产物，不要求复制源码或 node_modules。
const repoRoot = path.resolve(positional[0] || scriptRoot)
const outRoot = path.resolve(options['--out-root'] || process.env.CRABPAD_OUT_ROOT || scriptRoot)
const tools = path.resolve(options['--tools'] || path.join(repoRoot, 'target', 'release', process.platform === 'win32' ? 'crabpad-tools.exe' : 'crabpad-tools'))
const uiRoot = process.env.CRABPAD_UI_ROOT || path.join(repoRoot, 'ui')
const naiveRoot = process.env.CRABPAD_NAIVE_ROOT || path.join(uiRoot, 'node_modules', 'naive-ui')

// 首批提取面：用户点名的 8 个组件 + 其渲染子树会直接出现的内部件。
// 组件新增走 naive 原版组件时，把它的 style 模块加到这里重跑即可
// （漏提 = 该类名零样式，addComponent 之前的 `class_decl_count` 诊断可查）。
const MODULES = [
  ['global', 'es/_styles/global/index.cssr.mjs'],
  ['button', 'es/button/src/styles/index.cssr.mjs'],
  ['card', 'es/card/src/styles/index.cssr.mjs'],
  ['alert', 'es/alert/src/styles/index.cssr.mjs'],
  ['message', 'es/message/src/styles/index.cssr.mjs'],
  ['notification', 'es/notification/src/styles/index.cssr.mjs'],
  ['checkbox', 'es/checkbox/src/styles/index.cssr.mjs'],
  ['switch', 'es/switch/src/styles/index.cssr.mjs'],
  ['tag', 'es/tag/src/styles/index.cssr.mjs'],
  ['data-table', 'es/data-table/src/styles/index.cssr.mjs'],
  ['form', 'es/form/src/styles/form.cssr.mjs'],
  ['form-item', 'es/form/src/styles/form-item.cssr.mjs'],
  ['input', 'es/input/src/styles/input.cssr.mjs'],
  ['radio', 'es/radio/src/styles/radio.cssr.mjs'],
  ['radio-group', 'es/radio/src/styles/radio-group.cssr.mjs'],
  ['divider', 'es/divider/src/styles/index.cssr.mjs'],
  ['spin', 'es/spin/src/styles/index.cssr.mjs'],
  ['icon', 'es/icon/src/styles/index.cssr.mjs'],
  ['empty', 'es/empty/src/styles/index.cssr.mjs'],
  ['pagination', 'es/pagination/src/styles/index.cssr.mjs'],
  ['internal-close', 'es/_internal/close/src/styles/index.cssr.mjs'],
  ['internal-loading', 'es/_internal/loading/src/styles/index.cssr.mjs'],
  ['internal-wave', 'es/_internal/wave/src/styles/index.cssr.mjs'],
  // 图标本体：naive 的内部图标一律 `<i class="n-base-icon"><svg viewBox=…>`，
  // **svg 元素没有 width/height 属性**，尺寸全靠这里的 `1em`。漏提 = 每个
  // `n-base-icon` 塌成 0×0 ⇒ select 的 ▾、clear 的 ×、table 的排序箭头全不出现。
  ['internal-base-icon', 'es/_internal/icon/src/styles/index.cssr.mjs'],
  ['internal-clear', 'es/_internal/clear/src/styles/index.cssr.mjs'],
  // 浮层族（Teleport + VFollower）：选择器/菜单/气泡/选择器触发器/滚动条
  ['select', 'es/select/src/styles/index.cssr.mjs'],
  ['popover', 'es/popover/src/styles/index.cssr.mjs'],
  ['dropdown', 'es/dropdown/src/styles/index.cssr.mjs'],
  ['internal-selection', 'es/_internal/selection/src/styles/index.cssr.mjs'],
  ['internal-select-menu', 'es/_internal/select-menu/src/styles/index.cssr.mjs'],
  ['internal-scrollbar', 'es/_internal/scrollbar/src/styles/index.cssr.mjs'],
  ['modal', 'es/modal/src/styles/index.cssr.mjs'],
  ['slider', 'es/slider/src/styles/index.cssr.mjs'],
]

/**
 * vueuc 的 `Follower` 用 cssr 在运行时挂自己的两三条定位壳规则
 * （`.v-binder-follower-container` / `-content`）。它们**不在 naive 包里**，
 * 提取器扫不到——缺了它们，浮层宿主壳没有 `position:absolute` 与
 * `height:0`，菜单会以静态流把整页撑开。这里按 vueuc 源码原样烘进表。
 * （`> *` 的 pointer-events 规则**必须进表**：`.v-binder-follower-container`
 * 是 `pointer-events:none` 的零尺寸壳，浮层面板本体靠这条重新开启——缺了它，
 * 下拉/气泡/选择器菜单在宿主命中测试里对指针整体透明，点哪都是壳底下的东西。
 * 通配段必须显式 tag:'*'（specificity=0）；空 compound 是坏数据，消费器拒收。）
 */
const GLUE = [
  {
    chain: [{ combinator: '', tag: '', id: '', classes: ['v-binder-follower-container'], pseudos: [], pseudoElements: [], attrs: [] }],
    props: {
      position: 'absolute',
      left: '0',
      right: '0',
      top: '0',
      height: '0',
      'pointer-events': 'none',
      'z-index': 'auto',
    },
  },
  {
    chain: [{ combinator: '', tag: '', id: '', classes: ['v-binder-follower-content'], pseudos: [], pseudoElements: [], attrs: [] }],
    props: {
      position: 'absolute',
      'z-index': 'auto',
    },
  },
  {
    chain: [
      { combinator: '', tag: '', id: '', classes: ['v-binder-follower-container'], pseudos: [], pseudoElements: [], attrs: [] },
      { combinator: '', tag: '', id: '', classes: ['v-binder-follower-content'], pseudos: [], pseudoElements: [], attrs: [] },
      { combinator: '>', tag: '*', id: '', classes: [], pseudos: [], pseudoElements: [], attrs: [] },
    ],
    props: { 'pointer-events': 'all' },
  },
]

if (!fs.existsSync(naiveRoot)) {
  console.error(`找不到 naive-ui: ${naiveRoot}\n用 node tools/vue-nativec/extract-naive.mjs <含 ui/node_modules/naive-ui 的仓库根> 重跑`)
  process.exit(2)
}
const naiveVersion = JSON.parse(fs.readFileSync(path.join(naiveRoot, 'package.json'), 'utf8')).version

/**
 * `Style::apply` 认识的属性名（生效率对账口径）。直接从 Rust 源码里抓 `apply`
 * 函数体内的字符串字面量——不手抄一份「已知属性表」，避免两侧漂移后报告说谎。
 */
function rustKnownProps() {
  const root = path.join(repoRoot, 'crates', 'crabpad-runtime', 'src', 'vline')
  const style = fs.readFileSync(path.join(root, 'style.rs'), 'utf8')
  const timing = fs.readFileSync(path.join(root, 'animation.rs'), 'utf8')
  function method(src, anchor, after = 0) {
    const start = src.indexOf(anchor, after)
    if (after < 0 || start < 0) throw new Error(`Rust 属性入口缺失: ${anchor}（提取器需要更新）`)
    const begin = src.indexOf('{', start)
    let depth = 0
    for (let end = begin; end < src.length; end++) {
      if (src[end] === '{') depth++
      else if (src[end] === '}' && --depth === 0) return src.slice(begin, end + 1)
    }
    throw new Error(`Rust 属性入口未闭合: ${anchor}`)
  }
  const apply = 'pub fn apply(&mut self, key: &str, value: &str) -> bool {'
  const bodies = [method(style, apply),
    method(timing, 'fn part(key: &str) -> Option<usize> {', timing.indexOf('impl Animation {')),
    method(timing, apply, timing.indexOf('impl Transition {'))]
  const out = new Set()
  for (const body of bodies) {
    // `_` 前缀 = 引擎内部通道属性（如 `__placeholder-color`）
    for (const m of body.matchAll(/"([a-z_][a-z0-9_-]*)"/g)) out.add(m[1])
  }
  return out
}
const KNOWN = rustKnownProps()

const adapter = (sink) => ({
  adapter(id, css) {
    sink.push({ id, css: String(css) })
  },
  context: { ids: new Set(), styles: [] },
})

/** 产品同款 CSS parser：所有输入/中间表/原始日志都留在 target 的新空目录。 */
function parseComponentsWithRust(components) {
  if (!fs.existsSync(tools) || !fs.statSync(tools).isFile()) {
    throw new Error(`找不到 Rust CSS 编译器: ${tools}；先构建 release crabpad-tools，不能回退已删 JS parser`)
  }
  const tmp = path.join(outRoot, 'target', 'tmp')
  fs.mkdirSync(tmp, { recursive: true })
  const scratch = fs.mkdtempSync(path.join(tmp, 'naive-css-'))
  const inputs = path.join(scratch, 'ui', 'src')
  fs.mkdirSync(inputs, { recursive: true })
  fs.mkdirSync(path.join(scratch, 'crates', 'crabpad-runtime', 'src', 'vline'), { recursive: true })
  for (const [i, component] of components.entries()) {
    const file = `${String(i).padStart(2, '0')}-${component.name}.vue`
    component.source = `ui/src/${file}#style0`
    fs.writeFileSync(path.join(inputs, file), `<style>\n${component.text}\n</style>\n`, 'utf8')
  }
  const json = path.join(scratch, 'parsed-styles.json')
  const result = spawnSync(tools, ['styles', scratch, json, '--root', repoRoot], {
    cwd: repoRoot, encoding: 'utf8', timeout: 120000, maxBuffer: 32 * 1024 * 1024,
    env: { ...process.env, TEMP: tmp, TMP: tmp },
  })
  const log = `${result.stdout || ''}${result.stderr || ''}\nRUST_STYLES_EXIT_CODE=${result.status}\n`
  fs.writeFileSync(path.join(scratch, 'rust-styles.log'), log, 'utf8')
  if (result.error || result.status !== 0) {
    throw new Error(`Rust CSS 编译失败: ${result.error?.message || `exit=${result.status}`}\n${log}`)
  }
  const parsed = JSON.parse(fs.readFileSync(json, 'utf8'))
  const expected = new Set(components.map((c) => c.source))
  if (parsed.sources.length !== expected.size || parsed.sources.some((src) => !expected.has(src)) ||
      [...parsed.rules, ...parsed.atRules].some((r) => !expected.has(r.src))) {
    throw new Error(`Rust CSS 报告来源不匹配，拒绝遗漏/混入组件样式: ${json}`)
  }
  for (const component of components) {
    component.parsed = {
      rules: parsed.rules.filter((r) => r.src === component.source),
      atRules: parsed.atRules.filter((r) => r.src === component.source),
    }
  }
  console.log(`  Rust CSS       ${parsed.rules.length} rules / ${parsed.sources.length} sources → ${json}`)
}

const perComponent = []
const rules = []
const keyframes = []
const seen = new Map() // chain+decls → 首个来源（跨组件去重，同一规则只入表一次）
const propCount = new Map()
const unknownProps = new Map()
let pseudoElementRules = 0
let mediaRules = 0
let atRules = 0
let emptyRules = 0

const components = []
for (const [name, rel] of MODULES) {
  const file = path.join(naiveRoot, rel)
  if (!fs.existsSync(file)) {
    throw new Error(`必需样式 ${name}: 模块不存在 ${rel}`)
  }
  const mod = await import(pathToFileURL(file).href)
  const style = mod.default
  if (!style || typeof style.mount !== 'function') {
    throw new Error(`必需样式 ${name}: 默认导出不是 css-render 样式节点`)
  }
  const css = []
  // bPrefix 不传 = cssr 缺省 `n-`（与运行时 useStyle/useTheme 的 clsPrefix 缺省一致）
  style.mount({ id: `naive-${name}`, head: true, props: {}, ssr: adapter(css) })
  const lowered = lowerRadioDecoration(name, css.map((x) => x.css).join('\n'))
  components.push({ name, rel, css, text: lowered.css, nativeDecorations: lowered.count })
}
parseComponentsWithRust(components)
for (const { name, rel, css, text, parsed, nativeDecorations } of components) {
  let kept = 0
  let dup = 0
  for (const r of parsed.rules) {
    if (r.media) {
      mediaRules += 1
      if (typeof r.table !== 'string' || !r.table.startsWith('@media\t')) throw new Error(`Rust media encoding missing: ${name} ${r.selector}`)
      const key = r.table
      if (seen.has(key)) { dup += 1; continue }
      seen.set(key,name)
      rules.push({ table:r.table.trimEnd(), fields:ruleFields(r), src:name })
      kept += 1
      continue
    }
    // 伪元素规则由 Rust 侧 parse_chain 丢弃；这里先丢，表里不留死行。
    // 例外：`::placeholder` 是表单控件占位符的标准着色通道——重编码为
    // `__placeholder-color` 内部属性行（引擎在 input/textarea 值面消费，
    // 上游用它隐藏原生占位符、由 placeholder 元素接管显示）。只搬 `color`，
    // 其余声明与其它伪元素照旧丢弃并计数。
    if (hasPseudoElement(r.chain)) {
      const placeholderSegments = r.chain.filter((c) =>
        (c.pseudoElements || []).length === 1 && (c.pseudoElements[0] === '::placeholder' || c.pseudoElements[0] === ':placeholder')
        && (c.pseudos || []).length === 0)
      const totalPseudoElements = r.chain.reduce((sum, c) => sum + (c.pseudoElements || []).length, 0)
      const color = placeholderSegments.length === 1 && totalPseudoElements === 1
        ? r.decls.find((d) => d.prop === 'color')
        : null
      if (color) {
        const lowered = ruleFields({
          ...r,
          chain: r.chain.map((c) => ({ ...c, pseudoElements: [] })),
          decls: [{ prop: '__placeholder-color', value: color.value }],
        })
        if (lowered) {
          const key = lowered[1] + '\u0000' + lowered.slice(2).join('\u0000')
          if (!seen.has(key)) {
            seen.set(key, name)
            rules.push({ fields: lowered, src: name })
            kept += 1
            propCount.set('__placeholder-color', (propCount.get('__placeholder-color') || 0) + 1)
            continue
          }
          dup += 1
          continue
        }
      }
      pseudoElementRules += 1
      continue
    }
    for (const d of r.decls) {
      propCount.set(d.prop, (propCount.get(d.prop) || 0) + 1)
      if (!d.prop.startsWith('--') && !KNOWN.has(d.prop)) {
        unknownProps.set(d.prop, (unknownProps.get(d.prop) || 0) + 1)
      }
    }
    const fields = ruleFields(r)
    if (!fields) {
      emptyRules += 1
      continue
    }
    const key = fields[1] + '\u0000' + fields.slice(2).join('\u0000')
    if (seen.has(key)) {
      dup += 1
      continue
    }
    seen.set(key, name)
    rules.push({ fields, src: name })
    kept += 1
  }
  for (const at of parsed.atRules) {
    if (at.name === '@keyframes') {
      if (typeof at.table !== 'string' || !(at.table.startsWith('@keyframes\t') || at.table.startsWith('@media\t'))) {
        throw new Error(`Rust keyframe encoding missing: ${name} ${at.prelude}`)
      }
      keyframes.push(at.table)
    } else atRules += 1
  }
  perComponent.push({
    name,
    module: rel,
    nativeDecorations,
    cssBytes: Buffer.byteLength(text, 'utf8'),
    styleIds: css.map((x) => x.id),
    parsedRules: parsed.rules.length,
    kept,
    dup,
    atRules: parsed.atRules.map((a) => a.name),
  })
  console.log(`  ${name.padEnd(16)} ${String(Buffer.byteLength(text, 'utf8')).padStart(7)} B  ` +
    `rules ${String(parsed.rules.length).padStart(4)} → ${String(kept).padStart(4)}（重复 ${dup}）`)
}

// vueuc 定位壳（见上方 GLUE 注释）：与 naive 规则同表、同特异性口径。
// 不入 perComponent 报告——它们不是 naive 组件，来源单独记。
let glueRules = 0
for (const g of GLUE) {
  const fields = ruleFields({
    chain: g.chain,
    decls: Object.entries(g.props).map(([prop, value]) => ({ prop, value })),
  })
  if (!fields) continue
  const key = fields[1] + '\u0000' + fields.slice(2).join('\u0000')
  if (seen.has(key)) continue
  seen.set(key, 'vueuc:glue')
  rules.push({ fields, src: 'vueuc:glue' })
  glueRules += 1
}

if (!rules.length) {
  console.error('没有提取到任何规则——naive-ui 结构与提取器不匹配，拒绝写入空表')
  process.exit(3)
}

// 跨组件去重后再算「跨组件共享」的规则声明（缓存：同一规则多组件挂载）
let out = `# native-naive.tbl — 由 tools/vue-nativec/extract-naive.mjs 生成，请勿手改\n`
out += `# 源: naive-ui@${naiveVersion}（css-render 构建期 SSR 挂载，无 Vue/DOM）\n`
out += `# 组件: ${perComponent.map((c) => c.name).join(', ')}\n`
out += `# 胶水: vueuc v-binder 定位壳 ${glueRules} 条（Follower 运行时自挂，不在 naive 包内）\n`
out += `# 行: specificity \\t chain \\t prop \\t value \\t ...（与 native-styles.tbl 同口径）\n`
out += `# chain 段: comb,tag,id,classes,pseudos,pseudoElements,attrs；段间 |\n`
out += `# 值里的 var(--n-*) 由运行时**元素级**变量级联求值（组件根 inline cssVars）\n`
for (const table of keyframes) out += table
for (const r of rules) out += (r.table ?? r.fields.join('\t')) + '\n'
const TBL = path.join(outRoot, 'crates', 'crabpad-runtime', 'src', 'vline', 'native-naive.tbl')
fs.mkdirSync(path.dirname(TBL), { recursive: true })
fs.writeFileSync(TBL, out, 'utf8')

const report = {
  generatedAt: new Date().toISOString(),
  naiveVersion,
  naiveRoot,
  components: perComponent,
  tableRules: rules.length,
  keyframeDefinitions: keyframes.length,
  mediaRules,
  dropped: { mediaRules:0, pseudoElementRules, atRules, emptyRules, duplicateRules: [...seen.keys()].length - rules.length },
  unknownProps: [...unknownProps.entries()].sort((a, b) => b[1] - a[1]),
  props: [...propCount.entries()].sort((a, b) => b[1] - a[1]),
}
const OUT_JSON = path.join(outRoot, 'target', 'native-naive.json')
fs.mkdirSync(path.dirname(OUT_JSON), { recursive: true })
fs.writeFileSync(OUT_JSON, JSON.stringify(report, null, 1), 'utf8')

const known = report.props.filter(([p]) => p.startsWith('--') || KNOWN.has(p))
const knownDecls = known.reduce((n, [, c]) => n + c, 0)
const allDecls = report.props.reduce((n, [, c]) => n + c, 0)
console.log(`\nnaive 样式烘焙 · naive-ui@${naiveVersion}`)
console.log(`  组件        ${perComponent.length}`)
console.log(`  规则        ${rules.length} 条 → ${TBL}（含 vueuc 胶水 ${glueRules} 条）`)
console.log(`  关键帧      ${keyframes.length} 定义（消费 Rust 编码，含同名定义边界）`)
console.log(`  丢弃        @media 0（保留 ${mediaRules}） / 伪元素 ${pseudoElementRules} / 空规则 ${emptyRules} / 重复 ${report.dropped.duplicateRules}`)
console.log(`  属性认知    ${knownDecls}/${allDecls} 条声明（${((knownDecls / allDecls) * 100).toFixed(1)}%）`)
if (unknownProps.size) {
  const top = [...unknownProps.entries()].sort((a, b) => b[1] - a[1]).slice(0, 20)
  console.log(`  ⚠ 未识别    ${unknownProps.size} 种：${top.map(([p, n]) => `${p}×${n}`).join(' ')}`)
}
console.log(`  报告        ${OUT_JSON}`)
