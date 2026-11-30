// Naive UI 样式烘焙：复用 Rust styles，将 SSR CSS 编成原生组件规则表。
// 默认更新 backend/crates/crabpad-runtime/src/vline/native-naive.tbl；
// 显式 --out-root 保留隔离产物的 crates/... 布局，不写回在场表。
// 用法：node packages/crabpad-sdk/crabpad/tools/vue-nativec/extract-naive.mjs [repoRoot] [--out-root <目录>] [--tools <crabpad-tools>]
import fs from 'node:fs'
import path from 'node:path'
import { fileURLToPath, pathToFileURL } from 'node:url'
import { spawnSync } from 'node:child_process'
import { ruleFields, hasPseudoElement } from './tbl.mjs'
import { lowerRadioDecoration } from './radio-decoration.mjs'

const here = path.dirname(fileURLToPath(import.meta.url))
const scriptRoot = path.resolve(here, '../../../../..')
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
const repoRoot = path.resolve(positional[0] || scriptRoot)
const separateOutput = Boolean(options['--out-root'] || process.env.CRABPAD_OUT_ROOT)
const outRoot = path.resolve(options['--out-root'] || process.env.CRABPAD_OUT_ROOT || repoRoot)
const target = path.resolve(repoRoot, process.env.CARGO_TARGET_DIR || 'target')
const projectTemp = path.join(target, 'tmp')
const tools = path.resolve(options['--tools'] || path.join(target, 'release', process.platform === 'win32' ? 'crabpad-tools.exe' : 'crabpad-tools'))
const uiRoot = process.env.CRABPAD_UI_ROOT || path.join(repoRoot, 'ui')
const naiveRoot = process.env.CRABPAD_NAIVE_ROOT || path.join(uiRoot, 'node_modules', 'naive-ui')

// 使用原包的 style 模块；缺任一项即拒绝产出，而不是悄悄少一族组件。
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
  ['internal-base-icon', 'es/_internal/icon/src/styles/index.cssr.mjs'],
  ['internal-clear', 'es/_internal/clear/src/styles/index.cssr.mjs'],
  ['select', 'es/select/src/styles/index.cssr.mjs'],
  ['popover', 'es/popover/src/styles/index.cssr.mjs'],
  ['dropdown', 'es/dropdown/src/styles/index.cssr.mjs'],
  ['internal-selection', 'es/_internal/selection/src/styles/index.cssr.mjs'],
  ['internal-select-menu', 'es/_internal/select-menu/src/styles/index.cssr.mjs'],
  ['internal-scrollbar', 'es/_internal/scrollbar/src/styles/index.cssr.mjs'],
  ['modal', 'es/modal/src/styles/index.cssr.mjs'],
  ['slider', 'es/slider/src/styles/index.cssr.mjs'],
]

// vueuc Follower 自挂的定位壳不在 naive 包内。通配子段必须显式 tag:'*'
// （specificity=0），才能恢复面板的 pointer-events，而不引入坏的空 compound。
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
  console.error(`找不到 naive-ui: ${naiveRoot}\n用 node packages/crabpad-sdk/crabpad/tools/vue-nativec/extract-naive.mjs <含 ui/node_modules/naive-ui 的仓库根> 重跑`)
  process.exit(2)
}
const naiveVersion = JSON.parse(fs.readFileSync(path.join(naiveRoot, 'package.json'), 'utf8')).version

// 属性认名直接来自运行时 apply/part 函数，不另养一份名单。
function rustKnownProps() {
  const root = path.join(repoRoot, 'backend', 'crates', 'crabpad-runtime', 'src', 'vline')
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

// 产品同款 Rust CSS parser；输入、中间表和原始日志留在仓库外的项目 scratch。
function parseComponentsWithRust(components) {
  if (!fs.existsSync(tools) || !fs.statSync(tools).isFile()) {
    throw new Error(`找不到 Rust CSS 编译器: ${tools}；先构建 release crabpad-tools，不能回退已删 JS parser`)
  }
  const tmp = projectTemp
  fs.mkdirSync(tmp, { recursive: true })
  const scratch = fs.mkdtempSync(path.join(tmp, 'naive-css-'))
  const inputs = path.join(scratch, 'ui', 'src')
  fs.mkdirSync(inputs, { recursive: true })
  fs.mkdirSync(path.join(scratch, 'backend', 'crates', 'crabpad-runtime', 'src', 'vline'), { recursive: true })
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
const seen = new Map()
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
      seen.set(key, name)
      rules.push({ table: r.table.trimEnd(), fields: ruleFields(r), src: name })
      kept += 1
      continue
    }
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

// 保留生成表的兼容入口标记，避免目录重组改变已封存的组件表字节。
let out = `# native-naive.tbl — 由 packages/crabpad-sdk/crabpad/tools/vue-nativec/extract-naive.mjs 生成，请勿手改\n`
out += `# 源: naive-ui@${naiveVersion}（css-render 构建期 SSR 挂载，无 Vue/DOM）\n`
out += `# 组件: ${perComponent.map((c) => c.name).join(', ')}\n`
out += `# 胶水: vueuc v-binder 定位壳 ${glueRules} 条（Follower 运行时自挂，不在 naive 包内）\n`
out += `# 行: specificity \\t chain \\t prop \\t value \\t ...（与 native-styles.tbl 同口径）\n`
out += `# chain 段: comb,tag,id,classes,pseudos,pseudoElements,attrs；段间 |\n`
out += `# 值里的 var(--n-*) 由运行时**元素级**变量级联求值（组件根 inline cssVars）\n`
for (const table of keyframes) out += table
for (const r of rules) out += (r.table ?? r.fields.join('\t')) + '\n'
const TBL = separateOutput
  ? path.join(outRoot, 'crates', 'crabpad-runtime', 'src', 'vline', 'native-naive.tbl')
  : path.join(repoRoot, 'backend', 'crates', 'crabpad-runtime', 'src', 'vline', 'native-naive.tbl')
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
  dropped: { mediaRules: 0, pseudoElementRules, atRules, emptyRules, duplicateRules: [...seen.keys()].length - rules.length },
  unknownProps: [...unknownProps.entries()].sort((a, b) => b[1] - a[1]),
  props: [...propCount.entries()].sort((a, b) => b[1] - a[1]),
}
const OUT_JSON = separateOutput ? path.join(outRoot, 'target', 'native-naive.json') : path.join(target, 'native-naive.json')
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
