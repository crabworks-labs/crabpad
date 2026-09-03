/**
 * 多条件查找引擎（P2 Task 6）：纯函数、行级匹配、零正则。
 * 规则全部以汉字标识（包含/不包含/开头是/结尾是/整词匹配），
 * 条件经连接词（并且/或者/排除）按出现顺序左折叠组合成谓词链。
 * 语义：and → prev && cur；or → prev || cur；not → prev && !cur（排除 = "并且不是"）；
 * 首条件无连接词，直接取谓词。不支持跨行，调用方按行拆分后传入。
 */

/** 匹配规则（汉字标识见 RULE_LABELS） */
export type Rule = 'contains' | 'notContains' | 'startsWith' | 'endsWith' | 'wholeWord'

/** 条件间连接词（首条件恒为 null） */
export type Connector = 'and' | 'or' | 'not'

export interface FindCondition {
  id: number
  connector: Connector | null
  rule: Rule
  text: string
  caseSensitive: boolean
}

export const RULE_OPTIONS: readonly { value: Rule; label: string }[] = [
  { value: 'contains', label: '包含' },
  { value: 'notContains', label: '不包含' },
  { value: 'startsWith', label: '开头是' },
  { value: 'endsWith', label: '结尾是' },
  { value: 'wholeWord', label: '整词匹配' },
]

export const CONNECTOR_OPTIONS: readonly { value: Connector; label: string }[] = [
  { value: 'and', label: '并且' },
  { value: 'or', label: '或者' },
  { value: 'not', label: '排除' },
]

const RULE_LABELS: Readonly<Record<Rule, string>> = Object.fromEntries(
  RULE_OPTIONS.map((o) => [o.value, o.label]),
) as Readonly<Record<Rule, string>>

const CONNECTOR_LABELS: Readonly<Record<Connector, string>> = Object.fromEntries(
  CONNECTOR_OPTIONS.map((o) => [o.value, o.label]),
) as Readonly<Record<Connector, string>>

/** 单个条件文本是否为空（空条件 = 不可查找，面板据此禁用导航并提示） */
export function hasEmptyCondition(conditions: FindCondition[]): boolean {
  return conditions.some((c) => c.text === '')
}

/** 整词边界字符：仅 [A-Za-z0-9_] 视为词内字符（CJK 等其余字符天然构成边界） */
function isWordChar(c: string | undefined): boolean {
  if (c === undefined || c.length !== 1) return false
  return (
    (c >= 'a' && c <= 'z') || (c >= 'A' && c <= 'Z') || (c >= '0' && c <= '9') || c === '_'
  )
}

/** 整词命中位置（0-based，无命中 -1）：两侧均为行界或非词字符的首个出现处；
 * from = 从该偏移起向后搜索（枚举行内全部整词命中用） */
function wholeWordHit(hay: string, needle: string, from = 0): number {
  let i = hay.indexOf(needle, from)
  while (i !== -1) {
    const before = i > 0 ? hay[i - 1] : undefined
    const after = i + needle.length < hay.length ? hay[i + needle.length] : undefined
    if (!isWordChar(before) && !isWordChar(after)) return i
    i = hay.indexOf(needle, i + 1)
  }
  return -1
}

/** 单条件谓词（hay/needle 已按大小写敏感性归一） */
function predicate(rule: Rule, hay: string, needle: string): boolean {
  switch (rule) {
    case 'contains':
      return hay.includes(needle)
    case 'notContains':
      return !hay.includes(needle)
    case 'startsWith':
      return hay.startsWith(needle)
    case 'endsWith':
      return hay.endsWith(needle)
    case 'wholeWord':
      return wholeWordHit(hay, needle) !== -1
  }
}

/** 单行是否命中条件链（按出现顺序左折叠；含空文本条件时恒为 false） */
export function lineMatches(conditions: FindCondition[], line: string): boolean {
  if (conditions.length === 0) return false
  let result: boolean | null = null
  for (const c of conditions) {
    if (c.text === '') return false
    const hay = c.caseSensitive ? line : line.toLowerCase()
    const needle = c.caseSensitive ? c.text : c.text.toLowerCase()
    const cur = predicate(c.rule, hay, needle)
    if (result === null) {
      result = cur
      continue
    }
    switch (c.connector ?? 'and') {
      case 'and':
        result = result && cur
        break
      case 'or':
        result = result || cur
        break
      case 'not':
        result = result && !cur
        break
    }
  }
  return result === true
}

/** 全文行级匹配：返回命中的 0-based 行号（升序）；条件为空/含空文本 = 无匹配 */
export function matchLines(conditions: FindCondition[], lines: string[]): number[] {
  if (conditions.length === 0 || hasEmptyCondition(conditions)) return []
  const out: number[] = []
  for (let i = 0; i < lines.length; i++) {
    if (lineMatches(conditions, lines[i])) out.push(i)
  }
  return out
}

/** 行内首个可见命中（用于跳转后的光标定位/选中）：
 * 取各条件文本在该行的最早出现处；仅靠"不包含"等否定规则成立的行无可见命中，返回 null */
export interface HitSpan {
  /** 0-based 起始列 */
  start: number
  length: number
}

/** 行内全部可见命中（词级高亮用）：逐条件枚举该行所有出现处（否定规则无可见命中），
 * 输出按 start 升序（同 start 保留最长——重叠时取更完整词形） */
export function lineHits(conditions: FindCondition[], line: string): HitSpan[] {
  const spans: HitSpan[] = []
  for (const c of conditions) {
    if (c.text === '') continue
    const hay = c.caseSensitive ? line : line.toLowerCase()
    const needle = c.caseSensitive ? c.text : c.text.toLowerCase()
    const pushAll = (start: number, step: number): void => {
      let i = start
      while (i !== -1 && i <= hay.length - needle.length) {
        spans.push({ start: i, length: needle.length })
        i = hay.indexOf(needle, i + step)
      }
    }
    switch (c.rule) {
      case 'contains':
        pushAll(hay.indexOf(needle), 1)
        break
      case 'notContains':
        break
      case 'startsWith':
        if (hay.startsWith(needle)) spans.push({ start: 0, length: needle.length })
        break
      case 'endsWith':
        if (hay.endsWith(needle)) {
          spans.push({ start: hay.length - needle.length, length: needle.length })
        }
        break
      case 'wholeWord': {
        let i = wholeWordHit(hay, needle)
        while (i !== -1) {
          spans.push({ start: i, length: needle.length })
          i = wholeWordHit(hay, needle, i + needle.length)
        }
        break
      }
    }
  }
  spans.sort((a, b) => (a.start - b.start) || (b.length - a.length))
  // 去重叠（长词吞短词）：同区间起点已按长度优先，相邻重叠丢弃后者
  const out: HitSpan[] = []
  let lastEnd = -1
  for (const s of spans) {
    if (s.start >= lastEnd) {
      out.push(s)
      lastEnd = s.start + s.length
    }
  }
  return out
}

export function firstHit(conditions: FindCondition[], line: string): HitSpan | null {
  let best: HitSpan | null = null
  for (const c of conditions) {
    if (c.text === '') continue
    const hay = c.caseSensitive ? line : line.toLowerCase()
    const needle = c.caseSensitive ? c.text : c.text.toLowerCase()
    let start = -1
    switch (c.rule) {
      case 'contains':
        start = hay.indexOf(needle)
        break
      case 'notContains':
        start = -1
        break
      case 'startsWith':
        start = hay.startsWith(needle) ? 0 : -1
        break
      case 'endsWith':
        start = hay.endsWith(needle) ? hay.length - needle.length : -1
        break
      case 'wholeWord':
        start = wholeWordHit(hay, needle)
        break
    }
    if (start !== -1 && (best === null || start < best.start)) {
      best = { start, length: needle.length }
    }
  }
  return best
}

/** 人读摘要（状态展示），如「包含"错误" 并且 开头是"2026"（区分大小写）」；
 * 大小写注记仅标注"区分"（不区分为默认预期不赘述） */
export function describe(conditions: FindCondition[]): string {
  return conditions
    .map((c, i) => {
      const conn = i === 0 || c.connector === null ? '' : `${CONNECTOR_LABELS[c.connector]} `
      const cs = c.caseSensitive ? '（区分大小写）' : ''
      return `${conn}${RULE_LABELS[c.rule]}“${c.text}”${cs}`
    })
    .join(' ')
}
