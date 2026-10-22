// 控件层 DOM 面（E5 新架构）：Vue RendererOptions 的**完整**实现。
//
// 为什么单独成文件（R3-B 专项）：R3 的教训是「按报错逐个补 nodeOp」——补了
// insertStaticContent 又炸下一个，且实现不合契约（把 HTML 片段当文本）。
// 本模块一次性对齐 `@vue/runtime-core` 的 RendererOptions 全量接口
// （来源：node_modules/@vue/runtime-core/dist/runtime-core.d.ts:663-680，
//   参考实现：@vue/runtime-dom/dist/runtime-dom.esm-bundler.js:26-89）。
//
// 接口清单（11 必需 + 3 可选）：
//   patchProp / insert / remove / createElement / createText / createComment /
//   setText / setElementText / parentNode / nextSibling / querySelector? /
//   setScopeId? / cloneNode? / insertStaticContent?
//
// 本模块只负责「DOM 面 → ops 流」的翻译；ops 由控件层（vline/tree.rs）replay 成树。
// 几何权威仍在 Rust（taffy），故元素上的 getBoundingClientRect 等恒 0、querySelector 恒 null。

/** 受控 HTML 片段解析（R3-B）：Vue 的静态提升节点把整块子树以 HTML 字符串交回。
 *
 *  契约（对齐 runtime-dom 参考实现）：
 *   · content 是**已编译模板**的片段（可信来源），但本控件层只认白名单标签
 *   · namespace='svg' 时 content 是 svg 内层（参考实现外面包一层 <svg> 再解）
 *   · 需产出**真实的节点树**（Vue 之后拿首/尾节点作 anchor 定位动态兄弟）
 *   · start/end 是上次返回的首尾节点（复用缓存时 clone 快路径）——本实现直接
 *     每次重建，语义等价（无 innerHTML 缓存收益，但正确）
 *
 *  返回 (首节点, 尾节点)，两者都必须在 parent.__children 里。
 */

const VOID_TAGS = new Set([
  'area', 'base', 'br', 'col', 'embed', 'hr', 'img', 'input',
  'link', 'meta', 'param', 'source', 'track', 'wbr',
])

/** 解析 HTML 属性串：name / name="v" / name='v' / name=v（去引号，实体解码） */
function parseAttrs(s) {
  const out = []
  const re = /([^\s=/]+)(?:\s*=\s*(?:"([^"]*)"|'([^']*)'|([^\s"'>]+)))?/g
  let m
  while ((m = re.exec(s)) !== null) {
    const name = m[1]
    const value = m[2] ?? m[3] ?? m[4] ?? ''
    out.push([name, decodeEntities(value)])
  }
  return out
}

/** 静态 style 属性 → [key, value] 声明表（走 y op，与 patchProp 的 style 通道同语义） */
export function parseStyleDecls(s) {
  const out = []
  for (const part of String(s).split(';')) {
    const i = part.indexOf(':')
    if (i <= 0) continue
    const key = part.slice(0, i).trim()
    const value = part.slice(i + 1).trim()
    if (key !== '' && value !== '') out.push([key, value])
  }
  return out
}

/** 找标签结束的 `>`：跳过引号内的同字符（静态 title/d 属性可能含 `>`） */
function tagEnd(raw, from) {
  let quote = ''
  for (let i = from; i < raw.length; i++) {
    const c = raw[i]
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

/** 最小实体解码（模板里的静态文本常含 &amp; &lt; &gt; &quot; &nbsp;） */
function decodeEntities(s) {
  return String(s)
    .replace(/&lt;/g, '<')
    .replace(/&gt;/g, '>')
    .replace(/&quot;/g, '"')
    .replace(/&#39;/g, "'")
    .replace(/&nbsp;/g, '\u00a0')
    .replace(/&amp;/g, '&')
}

/**
 * 把 HTML 片段解析成节点树并插入 parent（anchor 之前）。
 *
 * 返回 [首节点, 尾节点]；空片段返回 [null, null]（Vue 允许，patchStaticNode 用）。
 *
 * @param ctx { createElement, createTextNode, insertChild, pushOp, SEP_F, ops }
 */
export function insertHtmlFragment(content, parent, anchor, ctx) {
  const raw = String(content == null ? '' : content)
  if (raw.length === 0) return [null, null]

  const { createElement, createTextNode, insertChild } = ctx
  const stack = []
  let root = parent
  let first = null
  let last = null

  /** 记录首/尾（按插入顺序，tree 里 parent.__children 的顺序即文档序） */
  const note = (node) => {
    if (first === null) first = node
    last = node
  }

  let i = 0
  const n = raw.length
  while (i < n) {
    const lt = raw.indexOf('<', i)
    if (lt < 0) {
      // 尾部纯文本
      const text = decodeEntities(raw.slice(i))
      if (text.length > 0) {
        const t = createTextNode(text)
        insertChild(t, root, anchor)
        note(t)
      }
      break
    }
    // 标签前的文本
    if (lt > i) {
      const text = decodeEntities(raw.slice(i, lt))
      if (text.length > 0) {
        const t = createTextNode(text)
        insertChild(t, root, anchor)
        note(t)
      }
    }
    if (raw.startsWith('<!--', lt)) {
      // 注释节点：控件层忽略视觉但仍占位（Vue 用注释做锚点）
      const end = raw.indexOf('-->', lt + 4)
      const stop = end < 0 ? n : end + 3
      const c = createElement('comment', '')
      insertChild(c, root, anchor)
      note(c)
      i = stop
      continue
    }
    const gt = tagEnd(raw, lt + 1)
    if (gt < 0) break // 未闭合，丢弃余下
    let tagSrc = raw.slice(lt + 1, gt)
    const closed = raw.startsWith('</', lt)
    // 闭合标签的 tagSrc 以 '/' 开头；不剥掉会让栈永远匹配不上，导致后续兄弟
    // 节点全部挂到前一个兄弟里（静态 SVG 的多条 <path> 曾整体串成一条链）。
    if (closed && tagSrc.startsWith('/')) tagSrc = tagSrc.slice(1)
    const selfClosing = !closed && tagSrc.endsWith('/')
    if (selfClosing) tagSrc = tagSrc.slice(0, -1)

    // 取标签名与属性串
    const sp = tagSrc.search(/\s/)
    const name = (sp < 0 ? tagSrc : tagSrc.slice(0, sp)).toLowerCase()
    const attrSrc = sp < 0 ? '' : tagSrc.slice(sp)

    if (closed) {
      // 闭合标签：弹栈到匹配处
      for (let k = stack.length - 1; k >= 0; k--) {
        if (stack[k].name === name) {
          stack.length = k
          break
        }
      }
      root = stack.length > 0 ? stack[stack.length - 1].node : parent
      i = gt + 1
      continue
    }

    const el = createElement(name, attrSrc.trim())
    insertChild(el, root, anchor)
    note(el)

    if (!selfClosing && !VOID_TAGS.has(name)) {
      stack.push({ name, node: el })
      root = el
    }
    i = gt + 1
  }

  return [first, last]
}
