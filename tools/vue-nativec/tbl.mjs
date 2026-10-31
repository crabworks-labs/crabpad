// 规则表（native-styles.tbl / native-naive.tbl）的编码口径。
//
// 两个来源共用本模块是硬约束：应用样式与 Naive UI 烘焙样式若各写一份
// specOf/chainCode，任何一侧漂移都会让「同一条 CSS 在两份表里权重不同」，
// 排查时看到的是「某个组件莫名被覆盖」而不是编码错误。

/** 组合符编码：空=未知（按后代）、d=后代、c=子、a=相邻、s=兄弟 */
export const combCode = { '': '', ' ': 'd', '>': 'c', '+': 'a', '~': 's' }

export const clean = (s) => String(s).replace(/[\t\r\n]+/g, ' ').trim()

/** specificity = id×1e6 + class×1e3 + tag（CSS b/c/d 权重） */
export function specOf(chain) {
  let ids = 0
  let clss = 0
  let tags = 0
  for (const c of chain) {
    if (c.id) ids += 1
    clss += c.classes.length
    if (c.tag) tags += 1
  }
  return ids * 1_000_000 + clss * 1_000 + tags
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
        `${(c.pseudos || []).join(' ')},${(c.pseudoElements || []).join(' ')}` +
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
    if (prop && value) decls.push(prop, value)
  }
  if (!decls.length) return null
  return [specOf(rule.chain), chainCode(rule.chain), ...decls]
}
