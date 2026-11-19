// naive-ui 样式面审计（2026-10-31 菜单批）：把 V 线当前消费的 naive 样式
// （crates/crabpad-runtime/src/vline/native-naive.tbl）逐条分类，产出「引擎缺口」排序清单——
// 回答「当前架构下 native-ui 的样式还有哪些没调好」，不再靠用户逐条报。
//
// 分类维度：
//   A. 属性消费：tbl 里的 prop ∈ style.rs 消费集 / 「登记不消费」清单 / 未知
//   B. 伪元素：naive cssr 源里的 ::before/::after（提取期整类剔除，tbl 为 0）
//   C. 媒体条件：编译期跳过的 @media 规则（响应式面，桌面影响评估）
//   D. !important：编译期剥掉的强制声明
//   E. 变量闭环：value 里 var(--n-x) 引用 vs naive 源定义集（未定义 = 运行期整条丢弃）
//   F. 选择器组合符：链上出现的组合符种类 vs parse_chain 支持集
//   G. 值形态抽查：消费属性的可疑值形态（gradient/ellipsis/sticky…）
//
// 运行：node tools/audit-naive-styles.cjs（零依赖；输出到 stdout）

const fs = require('fs')
const path = require('path')

const ROOT = path.join(__dirname, '..')
const TBL = path.join(ROOT, 'crates', 'crabpad-runtime', 'src', 'vline', 'native-naive.tbl')
const NAIVE_ES = path.join(ROOT, 'ui', 'node_modules', 'naive-ui', 'es')

// style.rs「登记不消费」清单（A.4 注释，cursor 已于 2026-10-31 转出）
const IGNORED = new Set([
  'user-select', 'transition', 'animation', 'filter',
  'word-break', 'content', 'border-collapse', 'font-variant-numeric',
  'color-scheme', 'background-clip', '-webkit-background-clip', 'background-size',
  '-webkit-appearance', '-moz-appearance', 'appearance',
  'text-decoration', 'text-underline-offset', 'letter-spacing',
])

// ── 读 tbl ──
const lines = fs.readFileSync(TBL, 'utf8').split('\n').filter((l) => l && !l.startsWith('#'))
const rules = []
for (const l of lines) {
  const f = l.split('\t')
  const chain = f[1] || ''
  const vars = new Set()
  for (let i = 3; i < f.length; i += 2) {
    const v = f[i] || ''
    for (const m of v.matchAll(/var\((--[a-z0-9-]+)\)/g)) vars.add(m[1])
  }
  const props = []
  for (let i = 2; i < f.length; i += 2) props.push(f[i])
  rules.push({ spec: f[0], chain, props, vars: [...vars], raw: l })
}

// 组件归属：链上第一个 n- 前缀类/tag
const componentOf = (chain) => {
  const m = chain.match(/(n-[a-z0-9-]+)/)
  return m ? m[1] : '(chrome)'
}

// ── A. 属性消费分类 ──
const propStats = new Map()
for (const r of rules) {
  const comp = componentOf(r.chain)
  for (const p of r.props) {
    const s = propStats.get(p) || { count: 0, comps: new Set(), vars: new Set() }
    s.count++
    s.comps.add(comp)
    r.vars.forEach((v) => s.vars.add(v))
    propStats.set(p, s)
  }
}
const ignoredUsed = [...propStats.entries()]
  .filter(([p]) => IGNORED.has(p))
  .sort((a, b) => b[1].count - a[1].count)

// ── B. 伪元素（naive cssr 源全文扫）──
const pseudoByComp = new Map()
const cssrFiles = []
const walk = (dir) => {
  for (const e of fs.readdirSync(dir, { withFileTypes: true })) {
    const p = path.join(dir, e.name)
    if (e.isDirectory()) walk(p)
    else if (e.name === 'index.cssr.mjs') cssrFiles.push(p)
  }
}
walk(NAIVE_ES)
for (const f of cssrFiles) {
  const d = fs.readFileSync(f, 'utf8')
  const rel = path.relative(NAIVE_ES, f).replace(/\\/g, '/')
  const comp = rel.split('/')[0] === '_internal' ? '_internal/' + rel.split('/')[1] : rel.split('/')[0]
  for (const m of d.matchAll(/::(before|after)/g)) {
    const s = pseudoByComp.get(comp) || { before: 0, after: 0 }
    s[m[1]]++
    pseudoByComp.set(comp, s)
  }
}

// ── C/D. 媒体与 !important（styles.css 编译面）──
const stylesCss = fs.readFileSync(path.join(ROOT, 'ui', 'src', 'styles.css'), 'utf8')
const mediaBlocks = (stylesCss.match(/@media[^{]+\{/g) || []).map((s) => s.trim())
const importantCount = (stylesCss.match(/!important/g) || []).length

// ── E. 变量闭环：tbl 引用的 --n-* vs naive 源定义集 ──
const definedVars = new Set()
const varDefFiles = []
const walkMjs = (dir) => {
  for (const e of fs.readdirSync(dir, { withFileTypes: true })) {
    const p = path.join(dir, e.name)
    if (e.isDirectory()) walkMjs(p)
    else if (e.name.endsWith('.mjs')) varDefFiles.push(p)
  }
}
walkMjs(NAIVE_ES)
for (const f of varDefFiles) {
  const d = fs.readFileSync(f, 'utf8')
  for (const m of d.matchAll(/"--(n-[a-z0-9-]+)"(?:\s*:|\]\s*=)/g)) definedVars.add('--' + m[1])
}
const usedVars = new Set()
for (const r of rules) r.vars.forEach((v) => usedVars.add(v))
const undefinedVars = [...usedVars].filter((v) => !definedVars.has(v))

// ── F. 组合符种类 ──
const combos = new Map()
for (const r of rules) {
  for (const seg of r.chain.split('|')) {
    const c = seg[0]
    if ('dcas'.includes(c)) combos.set(c, (combos.get(c) || 0) + 1)
  }
}

// ── G. 值形态抽查 ──
const valueShapes = { gradient: [], sticky: [], contents: [], ellipsis: [] }
for (const r of rules) {
  for (let i = 3; i < r.raw.split('\t').length; i += 2) {
    const v = (r.raw.split('\t')[i] || '').toLowerCase()
    const comp = componentOf(r.chain)
    if (v.includes('gradient')) valueShapes.gradient.push(comp)
    if (v === 'sticky') valueShapes.sticky.push(comp)
    if (v === 'contents') valueShapes.contents.push(comp)
    if (v === 'ellipsis') valueShapes.ellipsis.push(comp)
  }
}

// ── 输出 ──
console.log('=== native-ui 样式面审计（' + rules.length + ' 条规则） ===\n')

console.log('── A. 「登记不消费」属性 × naive 实际用量（降序）──')
for (const [p, s] of ignoredUsed) {
  console.log(`  ${p}: ${s.count} 条声明 / 组件 ${[...s.comps].slice(0, 6).join(', ')}${s.comps.size > 6 ? '…' : ''}`)
}

console.log('\n── B. 伪元素（提取期剔除 ⇒ 底色/装饰缺失候选）──')
for (const [comp, s] of [...pseudoByComp.entries()].sort()) {
  console.log(`  ${comp}: ::before×${s.before} ::after×${s.after}`)
}

console.log('\n── C. 媒体条件（编译期跳过）──')
console.log(`  styles.css @media 块 ${mediaBlocks.length} 个：${mediaBlocks.slice(0, 4).join(' ')}${mediaBlocks.length > 4 ? '…' : ''}`)

console.log('\n── D. !important（编译期剥除）──')
console.log(`  styles.css !important × ${importantCount}`)

console.log('\n── E. 变量闭环（tbl 引用但 naive 源未定义 ⇒ 运行期整条丢弃）──')
console.log(undefinedVars.length ? undefinedVars.map((v) => '  ' + v).join('\n') : '  （无——引用的全部有定义）')

console.log('\n── F. 选择器组合符分布（parse_chain 需全覆盖）──')
for (const [c, n] of [...combos.entries()].sort()) console.log(`  '${c}': ${n} 段`)

console.log('\n── G. 值形态抽查 ──')
for (const [k, arr] of Object.entries(valueShapes)) {
  if (arr.length) {
    const byComp = {}
    arr.forEach((c) => (byComp[c] = (byComp[c] || 0) + 1))
    console.log(`  ${k}: ${arr.length} 处 → ${Object.entries(byComp).map(([c, n]) => `${c}×${n}`).join(', ')}`)
  }
}
console.log('  outline 有界支持：solid/none、px 宽度/偏移、currentColor；非 solid 线型/显式 inherit 未认证。')
console.log('\n（审计完；修复优先级 = A 交互类 > B 可视装饰 > G 值形态 > C/D 响应式与强制）')
