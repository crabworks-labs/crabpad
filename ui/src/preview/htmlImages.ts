/** DOM-independent img tag rewriting for Vline, whose QuickJS DOM intentionally has no DOMParser. */
export type HtmlImageAttributes = Readonly<Record<string, string>>
export type HtmlImageRewriter = (attributes: HtmlImageAttributes, sourceTag: string) => string

function findTagEnd(source: string, from: number): number {
  let quote = ''
  for (let i = from; i < source.length; i++) {
    const c = source[i]
    if (quote !== '') {
      if (c === quote) quote = ''
    } else if (c === '"' || c === "'") {
      quote = c
    } else if (c === '>') {
      return i
    }
  }
  return -1
}

function decodeAttribute(value: string): string {
  return value.replace(/&(#x[0-9a-f]+|#\d+|amp|lt|gt|quot|apos|nbsp);/gi, (_whole, token: string) => {
    const lower = token.toLowerCase()
    if (lower === 'amp') return '&'
    if (lower === 'lt') return '<'
    if (lower === 'gt') return '>'
    if (lower === 'quot') return '"'
    if (lower === 'apos') return "'"
    if (lower === 'nbsp') return '\u00a0'
    const numeric = lower.startsWith('#x') ? Number.parseInt(lower.slice(2), 16) : Number.parseInt(lower.slice(1), 10)
    if (!Number.isFinite(numeric) || numeric <= 0 || numeric > 0x10ffff || (numeric >= 0xd800 && numeric <= 0xdfff)) return '\ufffd'
    return String.fromCodePoint(numeric)
  })
}

function parseAttributes(source: string): Record<string, string> {
  const attributes: Record<string, string> = Object.create(null)
  let i = 0
  while (i < source.length) {
    while (i < source.length && (/[\s/]/.test(source[i] ?? ''))) i++
    if (i >= source.length) break
    const start = i
    while (i < source.length && !/[\s=/>]/.test(source[i] ?? '')) i++
    if (i === start) { i++; continue }
    const name = source.slice(start, i).toLowerCase()
    while (i < source.length && /\s/.test(source[i] ?? '')) i++
    let value = ''
    if (source[i] === '=') {
      i++
      while (i < source.length && /\s/.test(source[i] ?? '')) i++
      const quote = source[i] === '"' || source[i] === "'" ? source[i++] : ''
      const valueStart = i
      if (quote !== '') {
        while (i < source.length && source[i] !== quote) i++
        value = source.slice(valueStart, i)
        if (source[i] === quote) i++
      } else {
        while (i < source.length && !/[\s>]/.test(source[i] ?? '')) i++
        value = source.slice(valueStart, i).replace(/\/$/, '')
      }
    }
    if (!(name in attributes)) attributes[name] = decodeAttribute(value)
  }
  return attributes
}

export function escapeHtmlAttribute(value: string): string {
  return String(value).replace(/&/g, '&amp;').replace(/"/g, '&quot;').replace(/</g, '&lt;').replace(/>/g, '&gt;')
}

export function escapeHtmlText(value: string): string {
  return String(value).replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;')
}

/** Rewrites actual <img> start tags only; markup/text around them is kept byte-for-byte. */
const IMAGE_REWRITE_BLOCK_TAGS = new Set([
  'audio', 'button', 'canvas', 'form', 'iframe', 'math', 'noembed', 'noframes',
  'noscript', 'object', 'plaintext', 'script', 'select', 'style', 'svg', 'template',
  'textarea', 'title', 'video', 'xmp',
])

export function rewriteHtmlImageTags(source: string, rewrite: HtmlImageRewriter): string {
  let result = ''
  let cursor = 0
  let blockedTag = ''
  while (cursor < source.length) {
    const lt = source.indexOf('<', cursor)
    if (lt < 0) { result += source.slice(cursor); break }
    result += source.slice(cursor, lt)
    const gt = findTagEnd(source, lt + 1)
    if (gt < 0) { result += source.slice(lt); break }
    const tag = source.slice(lt, gt + 1)
    if (source.startsWith('<!--', lt)) {
      const end = source.indexOf('-->', lt + 4)
      if (end < 0) { result += source.slice(lt); break }
      result += source.slice(lt, end + 3)
      cursor = end + 3
      continue
    }
    const name = /^<\s*(\/?)\s*([a-z][a-z0-9:-]*)/i.exec(tag)
    if (blockedTag === 'plaintext') {
      result += source.slice(lt)
      break
    }
    if (blockedTag !== '') {
      if (name?.[1] === '/' && name[2]?.toLowerCase() === blockedTag) blockedTag = ''
      result += tag
    } else if (name?.[1] !== '/' && name?.[2] && IMAGE_REWRITE_BLOCK_TAGS.has(name[2].toLowerCase())
      && !(name[2].toLowerCase() === 'svg' && /\/\s*>$/.test(tag))) {
      blockedTag = name[2].toLowerCase()
      result += tag
    } else {
      const opening = /^<\s*img(?=\s|\/?>)/i.exec(tag)
      if (opening === null) {
        result += tag
      } else {
        const attrSource = tag.slice(opening[0].length, -1).replace(/\/\s*$/, '')
        result += rewrite(parseAttributes(attrSource), tag)
      }
    }
    cursor = gt + 1
  }
  return result
}
