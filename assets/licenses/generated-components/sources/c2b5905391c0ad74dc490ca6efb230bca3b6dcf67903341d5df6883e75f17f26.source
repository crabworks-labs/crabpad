// 规则表（native-styles.tbl / native-naive.tbl）的编码口径。
//
// 两个来源共用本模块是硬约束：应用样式与 Naive UI 烘焙样式若各写一份
// specOf/chainCode，任何一侧漂移都会让「同一条 CSS 在两份表里权重不同」，
// 排查时看到的是「某个组件莫名被覆盖」而不是编码错误。

/** 组合符编码：空=未知（按后代）、d=后代、c=子、a=相邻、s=兄弟 */
export const combCode = { '': '', ' ': 'd', '>': 'c', '+': 'a', '~': 's' }

export const clean = (s) => String(s).replace(/[\t\r\n]+/g, ' ').trim()

/** specificity = id×1e6 + (类+属性+伪类)×1e3 + (标签+伪元素)（CSS b/c/d 权重）。
 *  属性选择器与类同权——组件 `.a.b` 与作者 `.c[attr]` 必须平手（源序决胜负）。 */
export function specOf(chain, depth = 0) {
  if (depth > 16) return 0
  let score = 0
  for (const c of chain) {
    score += (c.id ? 1_000_000 : 0) + (c.classes.length + (c.attrs || []).length) * 1_000
    for (const pseudo of c.pseudos || []) {
      if (pseudo.startsWith(':where(')) continue
      const match = /^:(?:not|is)\((.*)\)$/.exec(pseudo)
      score += match ? Math.max(0, ...selectorArguments(match[1]).map(argument => selectorScore(argument, depth + 1))) : 1_000
    }
    score += (c.pseudoElements || []).length + (c.tag && c.tag !== '*' ? 1 : 0)
  }
  return score
}

function selectorArguments(value) {
  let depth = 0, quote = '', start = 0
  const result = []
  for (let i = 0; i < value.length; i++) {
    const ch = value[i]
    if (quote) { if (ch === '\\') i++; else if (ch === quote) quote = ''; continue }
    if (ch === '"' || ch === "'") { quote = ch; continue }
    if (ch === '(' || ch === '[') depth++
    else if (ch === ')' || ch === ']') depth--
    else if (ch === ',' && depth === 0) { result.push(value.slice(start, i)); start = i + 1 }
  }
  result.push(value.slice(start))
  return result
}

function selectorScore(value, depth) {
  if (depth > 16 || value.length > 2048) return 0
  let score = 0
  for (let i = 0; i < value.length;) {
    const rest = value.slice(i)
    const token = /^(?:([.#])([\w-]+)|([a-zA-Z_][\w-]*))/.exec(rest)
    if (token) { score += token[1] === '#' ? 1_000_000 : token[1] === '.' ? 1_000 : 1; i += token[0].length; continue }
    if (value[i] === '[') {
      const end = value.indexOf(']', i + 1)
      if (end < 0) return 0
      score += 1_000; i = end + 1; continue
    }
    if (value[i] === ':') {
      const name = /^::?([\w-]+)/.exec(rest)
      if (!name) return 0
      let end = i + name[0].length
      let pseudo = name[0]
      if (value[end] === '(') {
        let nesting = 1, cursor = end + 1
        while (cursor < value.length && nesting) { if (value[cursor] === '(') nesting++; else if (value[cursor] === ')') nesting--; cursor++ }
        if (nesting) return 0
        pseudo = value.slice(i, cursor); end = cursor
      }
      score += name[0].startsWith('::') ? 1 : specOf([{tag:'',id:'',classes:[],attrs:[],pseudos:[pseudo],pseudoElements:[]}], depth)
      i = end; continue
    }
    i++
  }
  return score
}

// 段字段：comb,tag,id,classes,pseudos,pseudoElements,attrs
// 必须带 attrs：主题是**属性选择器**（`:root[data-theme='dark']`）——
// 不编码属性，三座主题块会全部塌成同一个 `,,,,:root,`，深浅绿互相覆盖（A.1 缺陷）。
// attrs 内的 `,` 转义为 %2C，避免与字段分隔符冲突。
const attrCode = (a) => clean(a).replace(/,/g, '%2C')

export function chainCode(chain) {
  return chain
    .map(
      (c) =>
        `${combCode[c.combinator] ?? 'd'},${c.tag || ''},${c.id || ''},${c.classes.join(' ')},` +
        `${(c.pseudos || []).map(pseudo => pseudo.replace(/,/g, '%2C')).join(' ')},${(c.pseudoElements || []).join(' ')}` +
        `,${(c.attrs || []).map(attrCode).join(' ')}`,
    )
    .join('|')
}

/** `::after`/`::before` 等伪元素规则：原生层无生成内容模型，整条丢弃（不猜） */
export function hasPseudoElement(chain) {
  return chain.some((c) =>
    (c.pseudoElements || []).length > 0 ||
    (c.pseudos || []).some((p) =>
      [':before', ':after', ':first-line', ':first-letter', ':placeholder', ':marker'].includes(p),
    ),
  )
}

/** 规则 → TSV 行字段 [spec, chain, prop, value, ...]；空声明返回 null */
export function ruleFields(rule) {
  const decls = []
  for (const d of rule.decls) {
    const prop = clean(d.prop)
    const value = clean(d.value)
    if (prop && value) decls.push((d.important ? '!' : '') + prop, value)
  }
  if (!decls.length) return null
  return [specOf(rule.chain), chainCode(rule.chain), ...decls]
}
