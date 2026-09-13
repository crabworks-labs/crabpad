/**
 * 会议纪要 Markdown 轻量渲染器（P7-M6）：纪要页签从 <pre> 纯文本升级为
 * 结构化渲染。安全模型 = **先全文 HTML 转义、再对纯文本做有限转换**——
 * 不引入外部依赖（vendored marked 属 markdown 插件私有资源，且 UMD 注入
 * 与 Monaco AMD 链有加载竞争教训），LLM 输出中任何 HTML/脚本字面量一律
 * 以文本呈现。支持的语法（纪要产物的实际覆盖面）：标题 #~######、
 * 分隔线 ---、引用 >、无序/有序列表、表格 |…|、粗体/斜体/行内码、段落。
 * 纯函数无 DOM，node:test 单测覆盖（含注入用例）。
 */

/** HTML 转义（第一道也是唯一一道防线：先于一切转换执行） */
export function escapeHtml(text: string): string {
  return text
    .replaceAll('&', '&amp;')
    .replaceAll('<', '&lt;')
    .replaceAll('>', '&gt;')
    .replaceAll('"', '&quot;')
    .replaceAll("'", '&#39;')
}

/** 行内转换（输入必为已转义文本）：粗体/斜体/行内码 */
export function renderInline(escaped: string): string {
  let out = escaped
  // 行内码优先且不参与其他转换：先提出 code span，以占位符回填
  const codes: string[] = []
  out = out.replace(/`([^`]+)`/g, (_m, code: string) => {
    codes.push(code)
    return `\u0000${codes.length - 1}\u0000`
  })
  out = out.replace(/\*\*([^*]+)\*\*/g, '<strong>$1</strong>')
  out = out.replace(/(^|[^*])\*([^*\s][^*]*)\*/g, '$1<em>$2</em>')
  out = out.replace(/\u0000(\d+)\u0000/g, (_m, i: string) => `<code>${codes[Number(i)]}</code>`)
  return out
}

interface Line {
  kind: 'h1' | 'h2' | 'h3' | 'h4' | 'h5' | 'h6' | 'hr' | 'quote' | 'ul' | 'ol' | 'table' | 'p'
  text: string
  /** 表格第二行是否为分隔行（仅 table 用） */
  isSeparator?: boolean
}

/** 表格分隔行判定：| --- | :---: | … */
function isTableSeparator(row: string): boolean {
  const cells = row.trim().replace(/^\|/, '').replace(/\|$/, '').split('|')
  return cells.length > 0 && cells.every((c) => /^\s*:?-{2,}:?\s*$/.test(c))
}

function splitTableRow(row: string): string[] {
  return row.trim().replace(/^\|/, '').replace(/\|$/, '').split('|').map((c) => c.trim())
}

/** 逐行分块（块级语法识别；未识别 = 段落行） */
export function classifyLines(lines: string[]): Line[] {
  const out: Line[] = []
  for (const raw of lines) {
    const line = raw.replace(/\s+$/, '')
    const heading = /^(#{1,6})\s+(.*)$/.exec(line)
    if (heading !== null) {
      out.push({ kind: `h${heading[1].length}` as Line['kind'], text: heading[2] })
      continue
    }
    if (/^\s*(---+|\*\*\*+|___+)\s*$/.test(line)) {
      out.push({ kind: 'hr', text: '' })
      continue
    }
    const quote = /^\s*&gt;\s?(.*)$/.exec(line)
    if (quote !== null) {
      out.push({ kind: 'quote', text: quote[1] })
      continue
    }
    const ul = /^\s*[-*+]\s+(.*)$/.exec(line)
    if (ul !== null) {
      out.push({ kind: 'ul', text: ul[1] })
      continue
    }
    const ol = /^\s*\d+[.)]\s+(.*)$/.exec(line)
    if (ol !== null) {
      out.push({ kind: 'ol', text: ol[1] })
      continue
    }
    if (line.trim().startsWith('|') && line.trim().endsWith('|')) {
      out.push({ kind: 'table', text: line, isSeparator: isTableSeparator(line) })
      continue
    }
    out.push({ kind: 'p', text: line })
  }
  return out
}

/** Markdown → HTML（输出已转义，可直接 v-html） */
export function renderMinutesMarkdown(markdown: string): string {
  const escaped = escapeHtml(markdown.replace(/\r\n?/g, '\n'))
  const classified = classifyLines(escaped.split('\n'))
  const html: string[] = []
  let i = 0
  const inline = (s: string): string => renderInline(s)
  while (i < classified.length) {
    const node = classified[i]
    switch (node.kind) {
      case 'h1':
      case 'h2':
      case 'h3':
      case 'h4':
      case 'h5':
      case 'h6':
        html.push(`<${node.kind}>${inline(node.text)}</${node.kind}>`)
        i += 1
        break
      case 'hr':
        html.push('<hr>')
        i += 1
        break
      case 'quote': {
        const buf: string[] = []
        while (i < classified.length && classified[i].kind === 'quote') {
          buf.push(inline(classified[i].text))
          i += 1
        }
        html.push(`<blockquote><p>${buf.join('<br>')}</p></blockquote>`)
        break
      }
      case 'ul':
      case 'ol': {
        const tag = node.kind
        const buf: string[] = []
        while (i < classified.length && classified[i].kind === tag) {
          buf.push(`<li>${inline(classified[i].text)}</li>`)
          i += 1
        }
        html.push(`<${tag}>${buf.join('')}</${tag}>`)
        break
      }
      case 'table': {
        const rows: string[] = []
        let header: string[] | null = null
        while (i < classified.length && classified[i].kind === 'table') {
          const row = classified[i]
          if (row.isSeparator) {
            // 分隔行：其前一表格行升级为表头
            if (rows.length > 0 && header === null) {
              header = splitTableRow(rows.pop() as string)
            }
          } else {
            rows.push(row.text)
          }
          i += 1
        }
        const cells = rows.map((r) => splitTableRow(r))
        const thead =
          header !== null
            ? `<thead><tr>${header.map((c) => `<th>${inline(c)}</th>`).join('')}</tr></thead>`
            : ''
        const body = cells
          .map((r) => `<tr>${r.map((c) => `<td>${inline(c)}</td>`).join('')}</tr>`)
          .join('')
        html.push(`<table>${thead}<tbody>${body}</tbody></table>`)
        break
      }
      case 'p': {
        const buf: string[] = []
        while (i < classified.length && classified[i].kind === 'p' && classified[i].text !== '') {
          buf.push(inline(classified[i].text))
          i += 1
        }
        // 连续空行跳过（纯空段落不产 <p>）
        if (buf.length > 0) html.push(`<p>${buf.join('<br>')}</p>`)
        else i += 1
        break
      }
    }
  }
  return html.join('\n')
}
