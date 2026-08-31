/**
 * 内容嗅探：无扩展名标签的 plaintext → 具体语言单向判定（纯函数）。
 * 顺序 JSON → SQL → Markdown → XML；全部不中返回 null。
 * 规则刻意保守（宁可不高亮不可错判）：JSON 需整体可解析；SQL 只看首非空行
 * 引导词；Markdown 特征计分达阈值；XML 需标签结构粗验。
 */

export type SniffKind = 'json' | 'sql' | 'markdown' | 'xml'

/** JSON.parse 尝试上限（超大文本跳过该项判定，防嗅探防抖卡顿） */
const JSON_SNIFF_MAX = 2 * 1024 * 1024

/** SQL 首行引导词（大小写不敏感；后随行尾/非单词字符，防 selectx 误判） */
const SQL_LEAD_WORDS = [
  'select', 'insert', 'update', 'delete', 'create', 'alter', 'drop', 'with',
  'truncate', 'merge', 'explain',
]

function sniffJson(text: string): boolean {
  const t = text.trimStart()
  if (!t.startsWith('{') && !t.startsWith('[')) return false
  if (text.length > JSON_SNIFF_MAX) return false
  try {
    JSON.parse(text)
    return true
  } catch {
    return false
  }
}

function sniffSql(text: string): boolean {
  for (const line of text.split('\n')) {
    const l = line.trim()
    if (l === '') continue
    const low = l.toLowerCase()
    return SQL_LEAD_WORDS.some((w) => low.startsWith(w) && (l.length === w.length || /\W/.test(l[w.length] ?? '')))
  }
  return false
}

function sniffMarkdown(text: string): boolean {
  let score = 0
  for (const line of text.split('\n')) {
    if (/^\s{0,3}#{1,6}(\s|$)/.test(line)) score += 2
    else if (/^\s{0,3}```/.test(line)) score += 2
    else if (/^\s*[-*+]\s/.test(line)) score += 1
    else if (/\[[^\]]+\]\([^)]*\)/.test(line)) score += 1
  }
  return score >= 2
}

function sniffXml(text: string): boolean {
  const t = text.trimStart()
  if (t.startsWith('<?xml')) return true
  if (!t.startsWith('<')) return false
  return /^<[A-Za-z_][\w.:-]*[\s>/]/.test(t) && (t.includes('</') || t.includes('/>'))
}

export function sniffLanguage(text: string): SniffKind | null {
  if (text.trim() === '') return null
  if (sniffJson(text)) return 'json'
  if (sniffSql(text)) return 'sql'
  if (sniffMarkdown(text)) return 'markdown'
  if (sniffXml(text)) return 'xml'
  return null
}
