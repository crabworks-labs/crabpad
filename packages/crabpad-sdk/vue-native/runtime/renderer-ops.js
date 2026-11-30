// 控件层 DOM 面（E5 新架构）：Vue RendererOptions 的**完整**实现 + HTML 片段解析。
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
// 本模块只负责「DOM 面 → ops 流」的翻译；ops 由控件层（crates/crabpad-runtime/src/vline/tree.rs）replay 成树。
// 几何权威仍在 Rust（taffy），故元素上的 getBoundingClientRect 等恒 0、querySelector 恒 null。
//
// 第十五批 B（2026-10-23）：原 dom-ops.js（HTML 片段解析）折入本文件——它是本模块
// insertStaticContent 的私有依赖、别处零引用。两份同正则的属性解析器合并成一个：
// dom-ops 里的 parseAttrs（带实体解码）其实是**无人调用**的那份，活的那份
// （renderer-ops 的 parseAttrPairs）不解码实体——合并取解码版，因为静态片段的属性
// 值本身是 HTML 编码文本（`title="A &amp; B"` 不剥实体就会把 `&amp;` 当字面画上）。
// 五个 *-entry.js 现在共用这里的 createDomOps + createPatchProp（经 ops-core.js）。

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

// V-html is used for Markdown/meeting preview content. The browser DOMPurify build
// cannot operate in QuickJS's deliberately small DOM, so the native renderer keeps
// the content grammar closed here instead of forwarding arbitrary attributes/tags.
const SAFE_VHTML_TAGS = new Set([
  'a', 'abbr', 'b', 'blockquote', 'br', 'code', 'del', 'div', 'em',
  'h1', 'h2', 'h3', 'h4', 'h5', 'h6', 'hr', 'img', 'li', 'ol', 'p',
  'pre', 's', 'span', 'strong', 'sub', 'sup', 'table', 'tbody', 'td',
  'th', 'thead', 'tr', 'ul',
])
const DROP_VHTML_CONTENT_TAGS = new Set([
  'audio', 'button', 'canvas', 'embed', 'form', 'iframe', 'math', 'object',
  'noembed', 'noframes', 'noscript', 'plaintext', 'script', 'select', 'style',
  'svg', 'template', 'textarea', 'title', 'video', 'xmp',
])
const SAFE_VHTML_GLOBAL_ATTRS = new Set(['class', 'id', 'lang', 'role', 'title', 'dir', 'data-src'])
const SAFE_VHTML_TAG_ATTRS = {
  a: new Set(['href', 'target', 'rel']),
  img: new Set(['src', 'alt', 'width', 'height', 'loading']),
  ol: new Set(['start', 'type']),
  li: new Set(['value']),
  td: new Set(['align', 'colspan', 'rowspan']),
  th: new Set(['align', 'colspan', 'rowspan', 'scope']),
}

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
function parseStyleDecls(s) {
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

function escapeHtmlAttribute(value) {
  return String(value).replace(/&/g, '&amp;').replace(/"/g, '&quot;').replace(/</g, '&lt;').replace(/>/g, '&gt;')
}

function safeVHtmlUrl(name, value) {
  const compact = String(value).replace(/[\u0000-\u0020\u007f]+/g, '').toLowerCase()
  if (compact.startsWith('javascript:') || compact.startsWith('vbscript:') || compact.startsWith('data:text/')) return false
  if (name === 'href') {
    if (/^https?:\/\//i.test(compact) || /^(mailto|tel):/i.test(compact)) return true
    if (/^[a-z][a-z0-9+.-]*:/i.test(compact) || compact.startsWith('//')) return false
    return true
  }
  if (name === 'src') {
    if (/^data:image\/(?:png|jpe?g|gif|webp|bmp|svg\+xml)(?:;|,)/i.test(compact)) return true
    if (/^https?:\/\//i.test(compact)) return /^https?:\/\/app\.local\//i.test(compact)
    if (/^[a-z][a-z0-9+.-]*:/i.test(compact) || compact.startsWith('//')) return false
  }
  return true
}

function safeVHtmlAttributes(tag, source) {
  const allowed = SAFE_VHTML_TAG_ATTRS[tag] || new Set()
  const result = []
  for (const [rawName, value] of parseAttrs(source)) {
    const name = rawName.toLowerCase()
    if (!SAFE_VHTML_GLOBAL_ATTRS.has(name) && !allowed.has(name)) continue
    if ((name === 'href' || name === 'src') && !safeVHtmlUrl(name, value)) continue
    if (['width', 'height', 'colspan', 'rowspan', 'start', 'value'].includes(name) && !/^\d{1,5}$/.test(value.trim())) continue
    result.push(`${name}="${escapeHtmlAttribute(value)}"`)
  }
  return result.join(' ')
}

/**
 * 把 HTML 片段解析成节点树并插入 parent（anchor 之前）。
 *
 * 返回 [首节点, 尾节点]；空片段返回 [null, null]（Vue 允许，patchStaticNode 用）。
 *
 * @param ctx { createElement, createTextNode, insertChild }
 */
function insertHtmlFragment(content, parent, anchor, ctx, options = {}) {
  const raw = String(content == null ? '' : content)
  if (raw.length === 0) return [null, null]

  const { createElement, createTextNode, insertChild } = ctx
  const sanitize = options.sanitize === true
  const dropped = []
  const stack = []
  let root = parent
  let first = null
  let last = null

  /** 记录首/尾（按插入顺序，tree 里 parent.__children 的顺序即文档序） */
  const note = (node) => {
    if (node.__parent !== parent) return
    if (first === null) first = node
    last = node
  }

  let i = 0
  const n = raw.length
  while (i < n) {
    if (sanitize && dropped[dropped.length - 1] === 'plaintext') break
    const lt = raw.indexOf('<', i)
    if (lt < 0) {
      // 尾部纯文本
      const text = sanitize && dropped.length > 0 ? '' : decodeEntities(raw.slice(i))
      if (text.length > 0) {
        const t = createTextNode(text)
        insertChild(t, root, anchor)
        note(t)
      }
      break
    }
    // 标签前的文本（危险元素子树整体丢弃）
    if (lt > i && (!sanitize || dropped.length === 0)) {
      const text = decodeEntities(raw.slice(i, lt))
      if (text.length > 0) {
        const t = createTextNode(text)
        insertChild(t, root, anchor)
        note(t)
      }
    }
    if (raw.startsWith('<!--', lt)) {
      // 注释节点：静态模板保留锚点；用户 v-html 内容则丢弃注释。
      const end = raw.indexOf('-->', lt + 4)
      const stop = end < 0 ? n : end + 3
      if (!sanitize) {
        const c = createElement('comment', '')
        insertChild(c, root, anchor)
        note(c)
      }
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
    let attrSrc = sp < 0 ? '' : tagSrc.slice(sp)

    if (sanitize) {
      if (dropped.length > 0) {
        if (closed && dropped[dropped.length - 1] === name) dropped.pop()
        else if (!closed && DROP_VHTML_CONTENT_TAGS.has(name) && !VOID_TAGS.has(name)
          && !(name === 'svg' && selfClosing)) dropped.push(name)
        i = gt + 1
        continue
      }
      if (DROP_VHTML_CONTENT_TAGS.has(name)) {
        // HTML ignores a trailing slash on ordinary elements (notably script).
        // Void elements such as embed must not suppress all later siblings; SVG
        // is foreign content and honors its self-closing syntax.
        if (!closed && !VOID_TAGS.has(name) && !(name === 'svg' && selfClosing)) dropped.push(name)
        i = gt + 1
        continue
      }
      // GFM task markers are read-only content, not form controls. Keep the
      // distinction without admitting input, its attributes or activation.
      if (name === 'input' && !closed) {
        const attrs = new Map(parseAttrs(attrSrc).map(([k, v]) => [k.toLowerCase(), v]))
        if (attrs.get('type')?.toLowerCase() === 'checkbox' && attrs.has('disabled')) {
          const mark = createTextNode(attrs.has('checked') ? '[x]' : '[ ]')
          insertChild(mark, root, anchor)
          note(mark)
        }
      }
      if (!SAFE_VHTML_TAGS.has(name)) {
        i = gt + 1
        continue
      }
      attrSrc = safeVHtmlAttributes(name, attrSrc)
    }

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

/** 浏览器只对无单位属性接受裸数字（runtime-dom 的 setStyle 同口径）；
 *  naive 的 inline style 常混数字（`zIndex: 3`、`opacity: .5`），补齐单位
 *  才不至于静默失效。 */
const UNITLESS = new Set([
  'z-index', 'opacity', 'flex', 'flex-grow', 'flex-shrink', 'font-weight',
  'line-height', 'order', 'zoom', 'aspect-ratio',
])

const toKebab = (name) =>
  name.startsWith('--') ? name : name.replace(/[A-Z]/g, (m) => '-' + m.toLowerCase())

/** 兄弟指针：`elementOnly` 时跳过文本/注释节点（v-if 锚点是注释，元素面与
 *  nodeOps 共用一份口径，否则两侧对「下一个兄弟」的理解会分叉）。
 *  本假 DOM 的文本/注释也带 `__tag`（`#text`/`#comment`），不能只按属性存在判。 */
const isElementNode = (n) =>
  !!n && n.__tag !== undefined && n.__tag !== '#text' && n.__tag !== '#comment'

function siblingOf(node, elementOnly) {
  const parent = node.__parent
  if (!parent) return null
  const kids = parent.__children
  let i = kids.indexOf(node)
  if (i < 0) return null
  for (i += 1; i < kids.length; i++) {
    if (!elementOnly || isElementNode(kids[i])) return kids[i]
  }
  return null
}

/** Vue 的 fallthrough 合并语义（runtime-core `mergeProps`：`isOn(key)` 分支把同名
 *  handler 收成 **数组** `[内部, 外部]`，两者都要执行）。组件根元素自带同名监听时
 *  一定走这条：naive `NButton` 的根 `<div>` 自己挂 `onMousedown/onKeyup/onKeydown`，
 *  `<AppButton @mousedown.prevent>` 拿到的 `onMousedown` 是数组。宿主派发入口若只
 *  认 `typeof === 'function'`，外部 handler 就被静默丢掉——真机症状即「菜单标题点了
 *  没反应、ops=0、diag 里连 error 都没有」。 */
export function handlerFns(value) {
  if (typeof value === 'function') return [value]
  if (Array.isArray(value)) {
    const out = []
    for (const v of value) if (typeof v === 'function') out.push(v)
    return out
  }
  return []
}

/** 内部诊断：QuickJS 的 stack 可能只有帧；读取/字符串化错误不得再次击穿 catch。 */
export function formatError(error) {
  let message = ''
  let stack = ''
  try {
    const value = error == null ? undefined : error.message
    if (value != null) message = String(value)
  } catch {}
  try {
    const value = error == null ? undefined : error.stack
    if (value != null) stack = String(value)
  } catch {}
  if (stack) return message && !stack.includes(message) ? message + '\n' + stack : stack
  if (message) return message
  try {
    return String(error) || '[empty error]'
  } catch {
    return '[unprintable error]'
  }
}

function eventProp(key) {
  const options = { capture: false, once: false, passive: false }
  let match
  while ((match = key.match(/(Once|Passive|Capture)$/)) && !/^on:?(Once|Passive|Capture)$/.test(key)) {
    options[match[1].toLowerCase()] = true
    key = key.slice(0, -match[1].length)
  }
  const type = key[2] === ':' ? key.slice(3) : key.slice(2).replace(/\B([A-Z])/g, '-$1').toLowerCase()
  return { type, ...options }
}

let eventSequence = 0

/** 元素监听器与 Vue invoker 共享一个有序列表；once 消费后更新 value 不重新注册。 */
export function attachEventTarget(target, handlers, changed = () => {}, onError) {
  target.__listeners = Object.create(null)
  target.__propListeners = Object.create(null)
  const direct = type => target.__listeners[type]?.some(record => !record.capture) || false
  const append = record => {
    const list = target.__listeners[record.type] || (target.__listeners[record.type] = [])
    record.removed = false
    record.attached = ++eventSequence
    record.remove = (notify = true) => {
      if (record.removed) return
      record.removed = true
      const index = list.indexOf(record)
      if (index >= 0) list.splice(index, 1)
      if (notify) changed(record.type, direct(record.type))
    }
    list.push(record)
    return record
  }
  target.addEventListener = (type, callback, options) => {
    if (typeof callback !== 'function' && typeof callback?.handleEvent !== 'function') return
    type = String(type)
    const capture = typeof options === 'boolean' ? options : !!options?.capture
    if (target.__listeners[type]?.some(record => !record.key && record.callback === callback && record.capture === capture)) return
    append({ type, callback, capture, once: !!options?.once, passive: !!options?.passive })
    changed(type, direct(type))
  }
  target.removeEventListener = (type, callback, options) => {
    const capture = typeof options === 'boolean' ? options : !!options?.capture
    target.__listeners[String(type)]?.find(record => !record.key && record.callback === callback && record.capture === capture)?.remove()
  }
  target.__patchListener = (key, value) => {
    const info = eventProp(key)
    const previous = target.__propListeners[key]
    if (handlerFns(value).length) {
      if (previous) previous.value = value
      else target.__propListeners[key] = append({ key, value, ...info })
    } else if (previous) {
      previous.remove(false)
      delete target.__propListeners[key]
    }
    changed(info.type, direct(info.type))
  }
  target.dispatchEvent = event => {
    dispatchDomEvent(target, event, handlers, onError)
    return !event?.defaultPrevented
  }
}

const eventStates = new WeakMap()
export function eventCurrentTarget(event) { return eventStates.get(event)?.currentTarget ?? event.__currentTarget ?? null }
export function stopNativeEvent(event, immediate = false) {
  const state = eventStates.get(event)
  if (state) { state.stopped = true; state.immediate ||= immediate }
}
export function preventNativeDefault(event) {
  if (!event.cancelable || eventStates.get(event)?.passive) return
  eventField(event, 'defaultPrevented', true)
}
const eventField = (event, name, value) => Object.defineProperty(event, name, { configurable: true, enumerable: true, writable: true, value })

const tagOf = node => String(node?.__tag || node?.tagName || '').toLowerCase()
const inputType = node => String(node?.getAttribute?.('type') || node?.type || 'text').toLowerCase()
const controlDisabled = node => !!node?.disabled || node?.getAttribute?.('disabled') === '' || node?.getAttribute?.('disabled') === 'true'
function elementRoot(node) {
  const seen = new Set()
  while (node?.__parent && node.__parent.nodeType !== 9 && !seen.has(node.__parent)) {
    seen.add(node)
    node = node.__parent
  }
  return node
}
function elements(root) {
  const out = [], pending = [root], seen = new Set()
  while (pending.length) {
    const node = pending.pop()
    if (!node || seen.has(node)) continue
    seen.add(node)
    if (node.nodeType === 1) out.push(node)
    pending.push(...(node.__children || []).slice().reverse())
  }
  return out
}
function formOwner(node, nodes) {
  const name = node.getAttribute?.('form')
  if (name != null) return nodes.find(el => tagOf(el) === 'form' && el.getAttribute?.('id') === name) || null
  const seen = new Set()
  for (let parent = node.__parent; parent && !seen.has(parent); parent = parent.__parent) {
    if (tagOf(parent) === 'form') return parent
    seen.add(parent)
  }
  return null
}
function checkableActivation(el, event) {
  if (event.type !== 'click' || Number(event.button || 0) !== 0 || controlDisabled(el)
    || tagOf(el) !== 'input' || !['checkbox', 'radio'].includes(inputType(el))) return null
  const type = inputType(el), checked = !!el.checked, indeterminate = !!el.indeterminate
  const previous = [[el, checked, indeterminate]]
  if (type === 'radio' && !checked) {
    const nodes = elements(elementRoot(el)), name = el.getAttribute?.('name') || el.name || ''
    const owner = formOwner(el, nodes)
    if (name) for (const node of nodes) {
      if (node !== el && tagOf(node) === 'input' && inputType(node) === 'radio' && node.checked
        && (node.getAttribute?.('name') || node.name || '') === name && formOwner(node, nodes) === owner) {
        previous.push([node, !!node.checked, !!node.indeterminate])
        node.checked = false
      }
    }
  }
  el.checked = type === 'checkbox' ? !checked : true
  if (type === 'checkbox') el.indeterminate = false
  return { previous, changed: type === 'checkbox' || !checked }
}
const labelActivations = new WeakSet()
function activateLabel(path, event, handlers, onError) {
  if (event.type !== 'click' || event.defaultPrevented || Number(event.button || 0) !== 0) return 0
  const label = path.find(node => tagOf(node) === 'label')
  if (!label || labelActivations.has(label)) return 0
  const labelable = node => ['button', 'select', 'textarea', 'meter', 'output', 'progress'].includes(tagOf(node))
    || tagOf(node) === 'input' && inputType(node) !== 'hidden'
  // Clicking another interactive descendant is not clicking the label surface.
  if (path.slice(0, path.indexOf(label)).some(node => labelable(node) || tagOf(node) === 'label'
    || tagOf(node) === 'a' && node.hasAttribute?.('href'))) return 0
  const name = label.getAttribute?.('for')
  const control = name == null ? elements(label).find(node => node !== label && labelable(node))
    : elements(elementRoot(label)).find(node => node.getAttribute?.('id') === name)
  if (!control || !labelable(control) || controlDisabled(control)) return 0
  labelActivations.add(label)
  try {
    return dispatchDomEvent(control, { type: 'click', bubbles: true, cancelable: true,
      button: 0, buttons: Number(event.buttons) || 0, detail: Number(event.detail) || 0,
      clientX: Number(event.clientX) || 0, clientY: Number(event.clientY) || 0,
      ctrlKey: !!event.ctrlKey, shiftKey: !!event.shiftKey, altKey: !!event.altKey, metaKey: !!event.metaKey,
    }, handlers, onError)
  } finally { labelActivations.delete(label) }
}

/** 一条事件路径：capture → target → bubble。监听器/模板 props 共用注册顺序；
 *  每个 listener 独立捕获异常，异步拒绝仍回到同一诊断通道。 */
export function dispatchDomEvent(el, e, handlers, onError) {
  if (!el || !e || !e.type) return 0
  if (eventStates.has(e)) throw new Error('Event is already being dispatched')
  const path = []
  const visited = new Set()
  for (let current = el; current && !visited.has(current); current = current.__parent || null) {
    visited.add(current)
    path.push(current)
  }
  const started = ++eventSequence
  const state = { stopped: false, immediate: false, passive: false, currentTarget: null }
  const originals = new Map(['preventDefault', 'stopPropagation', 'stopImmediatePropagation', 'composedPath'].map(name => [name, {
    descriptor: Object.getOwnPropertyDescriptor(e, name), value: e[name],
  }]))
  eventField(e, 'target', el)
  eventField(e, 'currentTarget', null)
  eventField(e, 'eventPhase', 0)
  eventField(e, 'defaultPrevented', !!e.defaultPrevented)
  eventField(e, 'preventDefault', function () {
    if (state.passive || !e.cancelable) return
    originals.get('preventDefault').value?.call(e)
    eventField(e, 'defaultPrevented', true)
  })
  eventField(e, 'stopPropagation', function () {
    state.stopped = true
    originals.get('stopPropagation').value?.call(e)
  })
  eventField(e, 'stopImmediatePropagation', function () {
    state.stopped = state.immediate = true
    originals.get('stopImmediatePropagation').value?.call(e)
  })
  eventField(e, 'composedPath', () => path.slice())
  eventStates.set(e, state)
  const activation = checkableActivation(el, e)
  let fired = 0
  const report = err => {
    if (!e.__vlineErrors) e.__vlineErrors = []
    e.__vlineErrors.push(formatError(err))
    if (onError) onError(e.__vlineErrors)
  }
  const fire = (callback, current) => {
    try {
      const result = typeof callback === 'function' ? callback.call(current, e) : callback.handleEvent(e)
      if (result && typeof result.then === 'function') Promise.resolve(result).then(undefined, report)
      fired++
    } catch (error) { report(error) }
  }
  const invoke = (current, capture, phase) => {
    state.currentTarget = current
    eventField(e, 'currentTarget', current)
    eventField(e, 'eventPhase', phase)
    const records = (current.__listeners?.[e.type] || []).slice()
    for (const record of records) {
      if (state.immediate) break
      if (record.removed || record.capture !== capture || (record.key && record.attached >= started)) continue
      if (record.once) record.remove()
      state.passive = record.passive
      const callbacks = record.key ? handlerFns(record.value) : [record.callback]
      for (const callback of callbacks) {
        if (state.immediate) break
        fire(callback, current)
      }
      state.passive = false
    }
    // Compatibility for hand-registered handler tables without a DOM registration.
    if (!capture && !state.immediate && !current.__propListeners) {
      const props = handlers?.get(current.__id)
      for (const key of Object.keys(props || {})) {
        const info = eventProp(key)
        if (info.type !== e.type || info.capture) continue
        for (const callback of handlerFns(props[key])) {
          if (state.immediate) break
          fire(callback, current)
        }
      }
    }
  }
  try {
    for (let index = path.length - 1; index > 0 && !state.stopped; index--) invoke(path[index], true, 1)
    if (!state.stopped) {
      invoke(el, true, 2)
      if (!state.immediate) invoke(el, false, 2)
    }
    if (e.bubbles) {
      for (let index = 1; index < path.length && !state.stopped; index++) invoke(path[index], false, 3)
    }
  } finally {
    eventStates.delete(e)
    state.passive = false
    eventField(e, 'currentTarget', null)
    eventField(e, 'eventPhase', 0)
    for (const [name, original] of originals) {
      if (original.descriptor) Object.defineProperty(e, name, original.descriptor)
      else delete e[name]
    }
  }
  if (activation) {
    if (e.defaultPrevented) {
      for (const [node, checked, indeterminate] of activation.previous) {
        node.checked = checked
        node.indeterminate = indeterminate
      }
    } else if (activation.changed) {
      for (const type of ['input', 'change']) fired += dispatchDomEvent(el, {
        type, bubbles: true, cancelable: false,
      }, handlers, onError)
    }
  }
  const labeled = activateLabel(path, e, handlers, onError)
  if (e.type === 'click' && !e.defaultPrevented && Number(e.button || 0) === 0) el.__activateFilePicker?.()
  return fired + labeled
}

/** 单条样式值 → ops 线形（数字补 px；分隔符换成空格，ops 靠 \x1e/\x1f 切分） */
export function styleString(prop, value) {
  if (value == null) return ''
  if (typeof value === 'number' && value !== 0 && !UNITLESS.has(prop)) return value + 'px'
  return String(value).replace(/[\x1e\x1f]/g, ' ')
}

/** style 绑定值归一：对象 / 字符串（`"max-height: calc(…)"`）/ 数组（naive 常传）
 *  → { kebab: 原值 }。runtime-dom 的 normalizeStyle 不在本栈（无 runtime-dom），
 *  这里自包含一份，语义对齐 Vue：后写覆盖前写、null/undefined 值丢弃。 */
export function normalizeStyleValue(input, out) {
  out = out || {}
  if (!input) return out
  if (typeof input === 'string') {
    for (const part of input.split(';')) {
      const i = part.indexOf(':')
      if (i > 0) out[toKebab(part.slice(0, i).trim())] = part.slice(i + 1).trim()
    }
    return out
  }
  if (Array.isArray(input)) {
    for (const item of input) normalizeStyleValue(item, out)
    return out
  }
  if (typeof input === 'object') {
    for (const k in input) if (input[k] != null) out[toKebab(k)] = input[k]
  }
  return out
}

/** attributes 只是读回镜像；样式真源仍是元素既有的 __styleStore。 */
function syncStyleAttribute(node) {
  if (!node.attributes) return
  const store = node.__styleStore
  const value = Object.keys(store).map((k) => `${k}:${store[k]}`).join(';')
  if (value) node.attributes.style = value
  else delete node.attributes.style
}

/** Vue patchProp（各入口共用的一份，替代此前四份内联实现）。
 *
 * 与 runtime-dom 的语义差都在「假 DOM 没有的东西」上：
 * · value/selected/checked/disabled 走 props 而非 attribute，必须同步到元素面，
 *   否则 v-model 读到的是陈旧值（静默错值，不报错）。
 * · class 在元素面留一份 `__className`，宿主探针（VLINE.inputs 按 className
 *   定位）才找得到动态绑定的控件。
 * · style 逐声明 diff：Vue 传下来的可能是对象/字符串/数组混合，一律归一成
 *   kebab 映射后写入当前样式表；对象只撤旧 vnode 声明，cssText/移除 style 才整表替换。
 */
export function createPatchProp(opts) {
  const { SEP_F, pushOp, handlers, fmt, setInnerHTML } = opts
  return (node, key, prev, next) => {
    if (key === 'innerHTML' && node.__tag !== 'svg' && typeof setInnerHTML === 'function') {
      setInnerHTML(node, next)
      return
    }
    if (key === 'src' && node.__resetImageSource) {
      if (next == null) node.removeAttribute('src')
      else node.setAttribute('src', String(next))
      return
    }
    if (key === 'value') {
      node._value = next
      node.value = next == null ? '' : String(next)
    } else if (key === 'selected') {
      if (next === true || next === '') {
        const p = node.__parent
        if (p && p.__tag === 'select') {
          const i = p.options.indexOf(node)
          if (i >= 0) p.selectedIndex = i
        }
      }
    } else if (key === 'checked') {
      node.checked = next === true || next === ''
    } else if (key === 'disabled') {
      node.disabled = next === true || next === ''
    }
    if (key === 'class') {
      const transition = [...(node.__transitionClasses || [])]
      if (transition.length) next = [next, ...transition].filter(Boolean).join(' ')
      node.__className = next == null ? '' : String(next)
      node.__class = node.__className
    }
    if (key === 'style') {
      const map = normalizeStyleValue(next)
      if ('__vShowOld' in node) {
        node.__vShowOld = 'display' in map ? styleString('display', map.display) : ''
        if (node.__vShowHidden) map.display = 'none'
      }
      const current = node.__styleStore || (node.__styleStore = Object.create(null))
      // Object patches own only previous vnode keys. Directives/followers may
      // write other inline values; only cssText/style removal replaces all owners.
      const removed = next && typeof next !== 'string' ? normalizeStyleValue(prev) : current
      for (const k in removed) {
        if (!(k in map) && k in current) {
          delete current[k]
          pushOp(`y${SEP_F}${node.__id}${SEP_F}${k}${SEP_F}-`)
        }
      }
      for (const k in map) {
        const v = styleString(k, map[k])
        if (v === '') {
          if (k in current) {
            delete current[k]
            pushOp(`y${SEP_F}${node.__id}${SEP_F}${k}${SEP_F}-`)
          }
        } else if (v !== current[k]) {
          current[k] = v
          pushOp(`y${SEP_F}${node.__id}${SEP_F}${k}${SEP_F}${v}`)
        }
      }
      syncStyleAttribute(node)
    } else if (key.startsWith('on')) {
      if (!handlers.has(node.__id)) handlers.set(node.__id, {})
      handlers.get(node.__id)[key] = next
      // 后缀选项在监听器里解析；宿主命中位按同类型全部注册的并集输出。
      if (node.__patchListener) node.__patchListener(key, next)
      else pushOp(`p${SEP_F}${node.__id}${SEP_F}${key}${SEP_F}${handlerFns(next).length ? '-' : '0'}`)
    } else {
      const value = fmt(next)
      if (node.attributes) {
        if (value === '-') delete node.attributes[key]
        else node.attributes[key] = value
      }
      pushOp(`p${SEP_F}${node.__id}${SEP_F}${key}${SEP_F}${value}`)
    }
    // prev identifies vnode-owned style removals; values converge against the
    // shared inline store so directive writes do not cause duplicate operations.
  }
}

/**
 * @param opts.SEP_F    字段分隔符（\x1f）
 * @param opts.pushOp   (opString) => void  —— 推一条 op
 * @param opts.handlers Map<id, {[eventKey]: fn}> —— 模板 `@event` 的 handler 登记表
 *                      （patchProp 写这里，**不**进元素的 `__listeners`；dispatchEvent
 *                      两条路都要叫醒，否则 emits 断链——见 dispatchEvent 注释）
 * @param opts.fmt      (v) => string  —— prop 值字符串化
 * @param opts.startId  已占用的最大 id（mount 手写 ROOT=1 的入口传 1，
 *                      让 Vue 的首个元素从 2 起，容器节点不被覆盖）
 * @param opts.getRoot  () => 挂载根容器（Teleport 的 `'body'` 目标）。入口常在
 *                      createDomOps **之后**才建容器，故取函数惰性求值。
 */
export function createDomOps(opts) {
  const { SEP_F, pushOp, handlers, fmt } = opts
  const getRoot = typeof opts.getRoot === 'function' ? opts.getRoot : null
  let nodeId = typeof opts.startId === 'number' ? opts.startId : 0
  let pointerRequestSequence = 0
  /** Host lookup: retain removed elements until the batch commits (Vue keyed moves). */
  const byId = new Map()
  const removed = new Set()

  /** style 面：属性赋值 → y op。
   *
   *  过去 el.style 是普通对象，v-show 之类的指令直接写 `el.style.display`
   *  不会进 ops 流，表现为「样式改了但画面没变」的静默失效。这里用 Proxy
   *  把直接赋值接到与 patchProp 相同的 y 通道，原生布局才看得到。
   */
  function cssName(key) {
    if (key.startsWith('--')) return key
    return key.replace(/[A-Z]/g, (m) => '-' + m.toLowerCase())
  }

  function createStyleFace(el) {
    const store = Object.create(null)
    // patchProp 的 style diff 以这份「元素当前样式表」为基准（el.style 直写也
    // 落在同一张表里，两侧口径才不会分叉）。
    el.__styleStore = store
    const write = (key, value) => {
      // cssText 是整表替换入口，须在 camelCase → kebab 转换前识别。
      if (key === 'cssText') {
        const map = Object.fromEntries(parseStyleDecls(value || ''))
        for (const name in store) if (!(name in map)) write(name, '')
        for (const name in map) write(name, map[name])
        return
      }
      const name = cssName(String(key))
      if (value == null || value === '') {
        if (!(name in store)) return
        delete store[name]
        syncStyleAttribute(el)
        pushOp(`y${SEP_F}${el.__id}${SEP_F}${name}${SEP_F}-`)
        return
      }
      const v = styleString(name, value)
      if (v === '') return
      if (store[name] === v) return
      store[name] = v
      syncStyleAttribute(el)
      pushOp(`y${SEP_F}${el.__id}${SEP_F}${name}${SEP_F}${v}`)
    }
    const target = {
      setProperty(name, value) {
        write(name, value)
      },
      removeProperty(name) {
        const n = cssName(String(name))
        const old = store[n] || ''
        write(n, '')
        return old
      },
      getPropertyValue(name) {
        return store[cssName(String(name))] || ''
      },
    }
    return new Proxy(target, {
      get(t, prop) {
        if (typeof prop === 'symbol') return Reflect.get(t, prop)
        if (prop in t) return t[prop]
        if (prop === 'cssText') {
          return Object.keys(store).map((k) => `${k}:${store[k]}`).join(';')
        }
        return store[cssName(prop)] || ''
      },
      set(t, prop, value) {
        if (typeof prop === 'symbol') return Reflect.set(t, prop, value)
        if (prop in t) t[prop] = value
        else write(prop, value)
        return true
      },
      has(t, prop) {
        return prop in t || (typeof prop === 'string' && cssName(prop) in store)
      },
      deleteProperty(t, prop) {
        if (typeof prop === 'string') write(prop, '')
        return true
      },
    })
  }

  /** 元素的 DOM 面。
   *
   *  几何权威在 Rust 控件层（taffy），但**浮层把这一面从只读观察推到了读写**：
   *  vueuc 的 `Follower.syncPosition` 每帧读 target/container 的
   *  `getBoundingClientRect()` 算 `transform: translate(…)`，再经
   *  `style.setProperty` / `setAttribute('v-placement')` 写回。因此：
   *  · rect 由 `VLINE.setRects` 按帧落进 `__rect`（未回传前仍是 0 几何，
   *    与旧「JS 不做几何操作」行为逐字节一致）；
   *  · 属性/样式写入必须**按值去重**——Follower 每帧写同值，不去重则
   *    「回传 rect → 写样式 → 重布局」的收敛循环永远跑不满；
   *  · `querySelector` 仍不猜选择器：只有挂载根（body/html/:root）由
   *    nodeOps 侧映射，元素级查询恒 null（组件都有 `if (!el) return` 守卫）。
   */
  function attachDomFace(el) {
    // Browser nodes are opaque host objects, not reactive plain objects.
    const svgTag = ['svg','g','path','rect','circle','ellipse','line','polyline','polygon','defs','clipPath'].includes(el.__tag)
    const identity = globalThis[svgTag ? 'SVGElement' : 'HTMLElement']
    if (identity?.prototype) Object.setPrototypeOf(el,identity.prototype)
    Object.defineProperty(el, Symbol.toStringTag, { value: svgTag ? 'SVGElement' : 'HTMLElement', configurable: true })
    el.__rect = null
    // Presented bounds and content size are independent channels. Deliver a
    // geometry signal only after the shell has published the whole native frame.
    el.__nativeGeometryObservers = new Set()
    el.__observeNativeGeometry = callback => {
      if (typeof callback !== 'function') throw new TypeError('Native geometry callback must be a function')
      const observer = { callback, rect: null }
      el.__nativeGeometryObservers.add(observer)
      return () => { el.__nativeGeometryObservers.delete(observer) }
    }
    el.__flushNativeGeometry = notified => {
      if (!el.__nativeGeometryObservers.size || !el.__rect || !scrollConnected()) return
      const report = error => {
        if (opts.onError) opts.onError([formatError(error)])
        else globalThis.console?.error(error)
      }
      for (const observer of [...el.__nativeGeometryObservers]) {
        if (!el.__nativeGeometryObservers.has(observer)) continue
        const previous = observer.rect
        if (previous && previous.every((value, index) => value === el.__rect[index])) continue
        observer.rect = el.__rect.slice()
        if (notified.has(observer.callback)) continue
        notified.add(observer.callback)
        try {
          const result = observer.callback()
          if (result && typeof result.then === 'function') Promise.resolve(result).catch(report)
        } catch (error) { report(error) }
      }
    }
    el.__nativeFrames = new Set()
    el.__observeNativeFrame = callback => {
      el.__nativeFrames.add(callback)
      if (el.__nativeFrames.size === 1) el.setAttribute('__nativeFrameObserver', 'true')
      return () => {
        el.__nativeFrames.delete(callback)
        if (!el.__nativeFrames.size) el.removeAttribute('__nativeFrameObserver')
      }
    }
    el.__setNativeFrame = frame => {
      if (!frame || !Array.isArray(frame.transitions) || !Array.isArray(frame.animations)
        || [...frame.transitions, ...frame.animations].some(motion => typeof motion?.name !== 'string'
          || motion.remainingMs !== null && (!Number.isFinite(motion.remainingMs) || motion.remainingMs < 0))) return
      el.__nativeFrame = frame
      for (const callback of [...el.__nativeFrames]) {
        if (el.__nativeFrames.has(callback)) callback(frame)
      }
    }
    el.__layoutSize = null
    el.__setLayoutSize = size => {
      el.__layoutSize = Array.isArray(size) && size.length === 8 && size.every(Number.isFinite) ? size : null
    }
    el.__resizeContentRect = () => {
      const s = el.__layoutSize
      if (!s) return el.getBoundingClientRect()
      return { x: s[4], y: s[5], left: s[4], top: s[5], width: s[6], height: s[7], right: s[4] + s[6], bottom: s[5] + s[7] }
    }
    el.querySelector = () => null
    el.querySelectorAll = () => []
    el.getBoundingClientRect = () => {
      const r = el.__rect
      const left = r ? r[0] : 0
      const top = r ? r[1] : 0
      const width = r ? r[2] : 0
      const height = r ? r[3] : 0
      return {
        x: left, y: top, left, top, width, height,
        right: left + width, bottom: top + height,
        toJSON() { return this },
      }
    }
    el.__scrollState = null
    let pendingScroll = {}
    const scrollConnected = () => {
      const root = getRoot?.(), seen = new Set()
      let current = el
      while (current && current !== root && !seen.has(current)) {
        seen.add(current)
        const parent = current.__parent
        current = parent?.__children?.includes(current) ? parent : null
      }
      return !!root && current === root
    }
    const requestScroll = (options, relative = false) => {
      if (!scrollConnected()) return
      if (options.behavior === 'smooth') throw new Error('smooth scrolling is not supported')
      if (options.behavior != null && !['auto', 'instant'].includes(options.behavior)) throw new Error('unsupported scroll behavior')
      const next = { ...pendingScroll }
      for (const axis of ['top', 'left']) {
        if (options[axis] === undefined) continue
        const value = Number(options[axis])
        if (!Number.isFinite(value)) throw new Error('expected a finite scroll offset')
        const offset = relative ? (next[axis] ?? (axis === 'top' ? el.scrollTop : el.scrollLeft)) + value : value
        if (!Number.isFinite(offset)) throw new Error('expected a finite scroll offset')
        next[axis] = offset
      }
      if (!Object.keys(next).length || JSON.stringify(next) === JSON.stringify(pendingScroll)) return
      pendingScroll = next
      pushOp(`p${SEP_F}${el.__id}${SEP_F}__scrollRequest${SEP_F}${JSON.stringify(next)}`)
    }
    el.__setScrollState = state => {
      const changed = state[0] !== el.scrollLeft || state[1] !== el.scrollTop
      el.__scrollState = state.slice()
      pendingScroll = {}
      return changed
    }
    el.scrollTo = (options, y) => requestScroll(typeof options === 'object' && options !== null ? options : { left: options, top: y ?? 0 })
    el.scrollBy = (options, y) => requestScroll(typeof options === 'object' && options !== null ? options : { left: options, top: y ?? 0 }, true)
    // 程序性聚焦 = 一条 q op（宿主在下一帧激活表单焦点/光标）。真实 DOM 的
    // focus 不在 DOM 树上，用 op 通道送出去，语义等价且不污染节点 diff。
    el.focus = () => {
      if (!scrollConnected()) return
      let current=el
      const seen=new Set()
      while(current && !seen.has(current)) {
        seen.add(current)
        if (current.disabled || current.hasAttribute?.('disabled') && current.getAttribute('disabled')!=='false'
          || current.hasAttribute?.('hidden') || current.hasAttribute?.('inert') || current.style?.display==='none') return
        current=current.__parent
      }
      if (el.__tag==='input' && el.getAttribute('type')==='hidden' || el.style?.visibility==='hidden') return
      if (!['input','textarea','button','select'].includes(el.__tag) && !(el.__tag==='a' && el.hasAttribute('href'))
        && !el.hasAttribute('tabindex') && !el.hasAttribute('tabIndex')) return
      globalThis.__vlinePendingFocus=el
      pushOp(`q${SEP_F}${el.__id}`)
    }
    el.blur = () => {
      if (globalThis.document?.activeElement === el) pushOp(`p${SEP_F}${el.__id}${SEP_F}__blurRequest${SEP_F}1`)
    }
    el.__activateFilePicker = () => {
      if (el.__tag !== 'input' || inputType(el) !== 'file' || controlDisabled(el) || !scrollConnected()) return
      if (!opts.requestFilePicker) {
        const error = new Error('File picking is not available in this host')
        error.name = 'NotSupportedError'
        throw error
      }
      opts.requestFilePicker(el)
    }
    let clicking = false
    el.click = () => {
      if (clicking || controlDisabled(el)) return
      clicking = true
      try {
        const event = { type: 'click', bubbles: true, cancelable: true, button: 0, buttons: 0, detail: 0, isTrusted: false }
        dispatchDomEvent(el, event, handlers, opts.onError)
      } finally { clicking = false }
    }
    el.classList = {
      // 与 patchProp/attribute 共用类名镜像，运行时 token 改动也进入同一 p 通道。
      add(...cs) {
        const classes = el.__class.split(/\s+/).filter(Boolean)
        for (const c of cs) if (c && !classes.includes(c)) classes.push(c)
        const value = classes.join(' ')
        if (value !== el.__class) el.setAttribute('class', value)
      },
      remove(...cs) {
        const value = el.__class.split(/\s+/).filter((x) => x && !cs.includes(x)).join(' ')
        if (value !== el.__class) el.setAttribute('class', value)
      },
      toggle(c, force) {
        const has = el.__class.split(/\s+/).includes(c)
        const on = force === undefined ? !has : !!force
        if (on && !has) el.classList.add(c)
        if (!on && has) el.classList.remove(c)
        return on
      },
      contains: (c) => el.__class.split(/\s+/).includes(c),
    }
    el.setAttribute = (k, v) => {
      const value = v == null ? '' : String(v)
      if (k === 'style') {
        el.style.cssText = value
        return
      }
      // 按值去重（见文件头：不去重则浮层收敛循环永不结束）。空串也要落 op——
      // `[v-overlap]` 这类「存在性」属性选择器靠它判定，`-` 才是移除。
      if (el.attributes[k] === value) return
      el.attributes[k] = value
      if (k === 'checked') el.__setDefaultChecked?.(true)
      if (k === 'src') el.__resetImageSource?.(value)
      if (k === 'class') {
        el.__className = value
        el.__class = value
      }
      pushOp(`p${SEP_F}${el.__id}${SEP_F}${k}${SEP_F}${fmt(value)}`)
    }
    el.removeAttribute = (k) => {
      if (k === 'style') {
        el.style.cssText = ''
        delete el.attributes.style
        return
      }
      if (!(k in el.attributes)) return
      delete el.attributes[k]
      if (k === 'checked') el.__setDefaultChecked?.(false)
      if (k === 'src') el.__resetImageSource?.('')
      if (k === 'class') {
        el.__className = ''
        el.__class = ''
      }
      pushOp(`p${SEP_F}${el.__id}${SEP_F}${k}${SEP_F}-`)
    }
    const attributeName = name => el.__namespace === 'svg' || svgTag ? String(name) : String(name).toLowerCase()
    el.getAttribute = (k) => {
      const name=attributeName(k)
      const key=Object.keys(el.attributes).find(key=>attributeName(key)===name)
      return key===undefined ? null : el.attributes[key]
    }
    el.hasAttribute = (k) => el.getAttribute(k)!==null
    el.appendChild = (c) => {
      el.__children.push(c)
      c.__parent = el
    }
    el.removeChild = (c) => {
      const i = el.__children.indexOf(c)
      if (i >= 0) el.__children.splice(i, 1)
    }
    attachEventTarget(el, handlers, (type, present) => {
      const key = 'on' + type.charAt(0).toUpperCase() + type.slice(1)
      pushOp(`p${SEP_F}${el.__id}${SEP_F}${key}${SEP_F}${present ? '-' : '0'}`)
    }, opts.onError)
    el.contains = (node) => {
      let c = node
      while (c) {
        if (c === el) return true
        c = c.__parent || null
      }
      return false
    }
    el.closest = () => null
    el.matches = () => false
    el.scrollIntoView = () => {}
    const pointerRequest = (pointerId, capture) => {
      pointerId = Number(pointerId)
      if (pointerId !== 1 || !globalThis.__vlineActivePointers?.has(pointerId)) {
        const error = new Error('No active mouse pointer for capture')
        error.name = 'NotFoundError'
        throw error
      }
      if (capture) {
        const root = getRoot?.(), seen = new Set()
        let current = el
        while (current && current !== root && !seen.has(current)) {
          seen.add(current)
          const parent = current.__parent
          current = parent?.__children?.includes(current) ? parent : null
        }
        if (!root || current !== root) {
          const error = new Error('Cannot capture a pointer on a detached element')
          error.name = 'InvalidStateError'
          throw error
        }
      } else {
        const pending = globalThis.__vlinePendingPointerCapture
        const owner = pending?.has(pointerId) ? pending.get(pointerId) : globalThis.__vlinePointerCapture?.get(pointerId)
        if (owner !== el) return
      }
      globalThis.__vlinePendingPointerCapture?.set(pointerId, capture ? el : null)
      pushOp(`p${SEP_F}${el.__id}${SEP_F}__pointerCaptureRequest${SEP_F}${JSON.stringify({ pointerId, capture, sequence: ++pointerRequestSequence })}`)
    }
    el.setPointerCapture = pointerId => pointerRequest(pointerId, true)
    el.releasePointerCapture = pointerId => pointerRequest(pointerId, false)
    el.hasPointerCapture = pointerId => globalThis.__vlinePointerCapture?.get(Number(pointerId)) === el
    const textControl = () => el.__tag === 'textarea' || el.__tag === 'input'
      && ['text', 'search', 'password', 'tel', 'url'].includes(inputType(el))
    el.__selection = { start: 0, end: 0, direction: 'none' }
    el.__setSelection = (start, end, direction = 'none') => {
      const length = String(el.value ?? '').length
      const offset = value => Math.min(length, Math.max(0, Math.trunc(Number(value)) || 0))
      end = offset(end)
      start = Math.min(offset(start), end)
      el.__selection = { start, end, direction: start === end ? 'none' : ['forward', 'backward'].includes(direction) ? direction : 'none' }
    }
    el.setSelectionRange = (start, end, direction) => {
      if (!textControl()) return
      el.__setSelection(start, end, direction)
      pushOp(`p${SEP_F}${el.__id}${SEP_F}__selectionRequest${SEP_F}${JSON.stringify(el.__selection)}`)
    }
    el.select = () => { if (textControl()) el.setSelectionRange(0, String(el.value ?? '').length) }
    Object.defineProperties(el, {
      selectionStart: { get: () => textControl() ? el.__selection.start : null,
        set: value => el.setSelectionRange(value, Math.max(Number(value) || 0, el.__selection.end), el.__selection.direction) },
      selectionEnd: { get: () => textControl() ? el.__selection.end : null,
        set: value => el.setSelectionRange(el.__selection.start, value, el.__selection.direction) },
      selectionDirection: { get: () => textControl() ? el.__selection.direction : null,
        set: value => el.setSelectionRange(el.__selection.start, el.__selection.end, value) },
    })
    // 滚动写入仅请求宿主；读回与尺寸均来自同一真实布局/滚动帧。
    Object.defineProperties(el, {
      nodeType: { get: () => 1 },
      nodeName: { get: () => el.tagName },
      childNodes: { get: () => el.__children },
      children: { get: () => el.__children.filter(isElementNode) },
      offsetTop: { get: () => {
        const rect = el.getBoundingClientRect()
        const parent = el.parentElement
        if (!parent) return rect.top
        return rect.top - parent.getBoundingClientRect().top + (parent.scrollTop || 0)
      } },
      tabIndex: { get: () => {
        const declared=el.getAttribute('tabindex') ?? el.getAttribute('tabIndex')
        if (declared !== null) { const value=Number(declared); return Number.isInteger(value) ? value : -1 }
        return ['input','textarea','button','select'].includes(el.__tag) || el.__tag==='a' && el.hasAttribute('href') ? 0 : -1
      }, set: value => el.setAttribute('tabindex',String(value)) },
      parentNode: { get: () => el.__parent || null },
      parentElement: {
        get: () => (isElementNode(el.__parent) ? el.__parent : null),
      },
      nextSibling: { get: () => siblingOf(el, false) },
      nextElementSibling: { get: () => siblingOf(el, true) },
      offsetWidth: { get: () => Math.round(el.__layoutSize?.[0] ?? el.__rect?.[2] ?? 0) },
      offsetHeight: { get: () => Math.round(el.__layoutSize?.[1] ?? el.__rect?.[3] ?? 0) },
      clientWidth: { get: () => Math.round(el.__layoutSize?.[2] ?? el.__rect?.[2] ?? 0) },
      clientHeight: { get: () => Math.round(el.__layoutSize?.[3] ?? el.__rect?.[3] ?? 0) },
      scrollWidth: { get: () => el.__scrollState?.[2] ?? el.clientWidth },
      scrollHeight: { get: () => el.__scrollState?.[3] ?? el.clientHeight },
      scrollLeft: { get: () => el.__scrollState?.[0] ?? 0, set: value => requestScroll({ left:value }) },
      scrollTop: { get: () => el.__scrollState?.[1] ?? 0, set: value => requestScroll({ top:value }) },
    })
    el.__class = ''
    el.__className = ''
    el.style = createStyleFace(el)
    el.options = []
    el.selectedIndex = -1
    el.value = ''
    if (el.__tag === 'input') {
      const emptyFiles = Object.freeze(Object.defineProperty([], 'item', { value: () => null }))
      let value = '', files = emptyFiles
      el.__setNativeFiles = next => { files = next }
      Object.defineProperties(el, {
        files: { get: () => inputType(el) === 'file' ? files : null },
        value: { get: () => inputType(el) === 'file' ? (files.length ? 'C:\\fakepath\\' + files[0].name : '') : value,
          set: next => {
            next = String(next ?? '')
            if (inputType(el) !== 'file') { value = next; return }
            if (next !== '') {
              const error = new Error('A file input value can only be cleared, not assigned a path')
              error.name = 'InvalidStateError'
              throw error
            }
            files = emptyFiles
          } },
      })
    }
    el.valueAsNumber = 0
    if (el.__tag === 'input') {
      // The content attribute is the initial/default state. A property write
      // (including radio peer clearing and canceled activation) owns the live state.
      let checked = false, dirty = false, published
      const publish = value => {
        checked = !!value
        if (published === checked) return
        published = checked
        pushOp(`p${SEP_F}${el.__id}${SEP_F}__checked${SEP_F}${checked}`)
      }
      el.__setDefaultChecked = value => { if (!dirty) publish(value) }
      Object.defineProperty(el, 'checked', {
        get: () => checked,
        set: value => { dirty = true; publish(value) },
      })
    } else el.checked = false
    el.disabled = false
    el.textContent = ''
    el.innerHTML = ''
    el.dataset = {}
    el.attributes = {}
    el.tagName = String(el.__tag || '').toUpperCase()
    if (el.tagName === 'IMG') {
      el.__imageRequest = 0
      el.__imageState = { status: 'empty', width: 0, height: 0, generation: null }
      el.__resetImageSource = source => {
        el.__imageRequest++
        el.__imageState = { status: source ? 'pending' : 'empty', width: 0, height: 0, generation: null }
        pushOp(`p${SEP_F}${el.__id}${SEP_F}__imageRequest${SEP_F}${el.__imageRequest}`)
      }
      Object.defineProperties(el, {
        src: { get: () => el.getAttribute('src') || '', set: value => el.setAttribute('src', String(value)) },
        currentSrc: { get: () => el.__imageState.status === 'empty' ? '' : el.src },
        complete: { get: () => el.__imageState.status !== 'pending' },
        naturalWidth: { get: () => el.__imageState.width },
        naturalHeight: { get: () => el.__imageState.height },
      })
      for (const type of ['load', 'error']) {
        let callback = null
        Object.defineProperty(el, `on${type}`, {
          get: () => callback,
          set: value => {
            callback = typeof value === 'function' ? value : null
            el.__patchListener(`on:${type}`, callback)
          },
        })
      }
    }
    // getRootNode 沿真实父链取文档；不越过 document 去 window。
    el.getRootNode = () => {
      let current = el
      while (current.__parent && current.nodeType !== 9) current = current.__parent
      return current
    }
    return el
  }

  /** 建一个「元素」节点并推 create op（不建 ops 的节点用于内部占位） */
  function makeElement(tag, attrSrc) {
    const id = ++nodeId
    const el = attachDomFace({
      __id: id,
      __tag: tag,
      __children: [],
      __parent: null,
    })
    byId.set(id, el)
    // 静态片段里的属性（class/style 等）转成 prop ops，让控件层拿到样式类
    if (attrSrc) {
      for (const [k, v] of parseAttrs(attrSrc)) {
        el.attributes[k] = v
        if (k === 'class') el.__class = el.__className = v
        if (k === 'style') el.__styleSrc = v
        // 静态 <option value=…>／<input value=…> 不走 patchProp：DOM 值面须
        // 同步到位（vModelSelect 的 getValue 读 `_value` 优先于 `value`）
        if (k === 'value') {
          el.value = v
          el._value = v
        }
        if (k === 'disabled') el.disabled = true
        if (k === 'selected') el.__staticSelected = true
      }
    }
    if (tag === 'select') {
      el.options = []
      el.selectedIndex = -1
      el.multiple = false
      el.value = ''
    }
    pushOp(`c${SEP_F}${id}${SEP_F}${tag}`)
    if ('checked' in el.attributes) el.__setDefaultChecked?.(true)
    if ('src' in el.attributes) el.__resetImageSource?.(el.attributes.src)
    if (el.__className) pushOp(`p${SEP_F}${id}${SEP_F}class${SEP_F}${el.__className}`)
    if (el.__styleSrc) {
      // 静态 style 必须逐声明走 y op：p style 只会存成无意义的属性串，样式不生效。
      for (const [k, v] of parseStyleDecls(el.__styleSrc)) {
        el.style.setProperty(k, v)
      }
    }
    // 其余静态属性全部进 props：SVG 的 viewBox/d/stroke* 只在这里到达控件层
    // （Vue 静态提升把整棵子树以 HTML 串交回，不经过 patchProp）。
    for (const k in el.attributes) {
      if (k === 'class' || k === 'style') continue
      pushOp(`p${SEP_F}${id}${SEP_F}${k}${SEP_F}${el.attributes[k]}`)
    }
    return el
  }

  /** 装载根节点（tag 由入口决定：ROOT / OVL）。
   *
   *  计数器归零后建根 ⇒ 根**恒占 id=1**，其后 Vue 的 createElement 从 2 起。
   *  旧版五个入口各自手写 `ops.push('c,1,ROOT')` + `nodeId = 1`，血训原文是
   *  「不设 nodeId 会让 Vue 复用 id=1 覆盖 ROOT」——把两步收进一个调用，
   *  顺序与撞号都不再可能出错（同一 runtime 重复 mount 也保持该不变式）。
   */
  function makeRoot(tag) {
    nodeId = 0
    const root = makeElement(tag, '')
    if (globalThis.document?.__vlineDocument) root.__parent = globalThis.document
    return root
  }

  /** 建文本节点（推 t op）。`nodeType`/`parentNode` 给到第三方库的节点判定
   *  （vueuc 的 `getParentNode` 按 `nodeType === 9` 收口，缺 nodeType 会把
   *   文本节点当元素继续往上走）。 */
  function makeText(text) {
    const id = ++nodeId
    pushOp(`t${SEP_F}${id}${SEP_F}${text}`)
    return {
      __id: id,
      __text: text,
      __tag: '#text',
      [Symbol.toStringTag]: 'Text',
      __parent: null,
      nodeType: 3,
      textContent: String(text == null ? '' : text),
      get parentNode() {
        return this.__parent || null
      },
      get nextSibling() {
        return siblingOf(this, false)
      },
      // 真浏览器语义（2026-10-31 naive select 补）：生产 Vue 的 Fragment 锚点是
      // **空文本节点**，vueuc 的 VResizeObserver 在 onMounted 里观察
      // `$el.nextElementSibling`（slot 内容的元素）——缺这个键会拿到 undefined，
      // `undefined !== null` 恒真 ⇒ 注册到 undefined ⇒ ResizeObserver 永不回调
      // ⇒ 虚拟列表量不到容器高、naive 下拉菜单永远渲染 0 行（真机症状：
      // 菜单白面板开出、选项整片缺席）。
      get nextElementSibling() {
        return siblingOf(this, true)
      },
    }
  }

  /** 注释节点（v-if/Teleport 锚点）：同文本节点，给第三方库一套 nodeType 语义 */
  function makeComment(text) {
    const id = ++nodeId
    pushOp(`m${SEP_F}${id}`)
    return {
      __id: id,
      __text: text == null ? '' : String(text),
      __tag: '#comment',
      [Symbol.toStringTag]: 'Comment',
      __parent: null,
      nodeType: 8,
      textContent: '',
      get parentNode() {
        return this.__parent || null
      },
      get nextSibling() {
        return siblingOf(this, false)
      },
      // 同 makeText：注释锚点也可能充当 Fragment 锚（v-if 关闭分支），VResizeObserver
      // 从 `$el.nextElementSibling` 找观察目标，缺键 = 注册到 undefined
      get nextElementSibling() {
        return siblingOf(this, true)
      },
    }
  }

  /** 把 child 插到 parent（anchor 之前），并推 insert op */
  function insertChild(child, parent, anchor) {
    if (child === anchor) return
    // runtime-core keyed move 直接调用 insert；先摘除再定位 anchor，同批 r→i
    // 也让原生 Tree::apply（Insert 不自动摘除）保持同一份父子顺序。
    if (child.__parent) removeChild(child)
    removed.delete(child) // keyed reparent/reorder in the same native replay batch
    const idx = anchor ? parent.__children.indexOf(anchor) : -1
    if (idx >= 0) parent.__children.splice(idx, 0, child)
    else parent.__children.push(child)
    child.__parent = parent
    // <select> 的 options 由 <option> 子节点维护（Vue v-model 读 el.options.length）
    if (parent.__tag === 'select' && child.__tag === 'option') {
      const oi = anchor ? parent.options.indexOf(anchor) : -1
      if (oi >= 0) parent.options.splice(oi, 0, child)
      else parent.options.push(child)
      if (child.__staticSelected) parent.selectedIndex = parent.options.indexOf(child)
    }
    pushOp(
      `i${SEP_F}${child.__id}${SEP_F}${parent.__id}${SEP_F}${anchor ? anchor.__id : '-'}`,
    )
  }

  /** 摘除 child（推 r op） */
  function removeChild(child) {
    const parent = child.__parent
    if (parent) {
      const idx = parent.__children.indexOf(child)
      if (idx >= 0) parent.__children.splice(idx, 1)
      if (parent.__tag === 'select' && child.__tag === 'option') {
        const oi = parent.options.indexOf(child)
        if (oi >= 0) parent.options.splice(oi, 1)
      }
    }
    child.__parent = null
    removed.add(child)
    pushOp(`r${SEP_F}${child.__id}`)
  }

  // Match native batch-end reclamation, without scanning the whole live tree.
  function releaseRemoved() {
    for (const root of removed) {
      const pending = [root]
      while (pending.length) {
        const node = pending.pop()
        if (byId.get(node.__id) === node) {
          byId.delete(node.__id)
          handlers.delete(node.__id)
        }
        if (node.__children) for (const child of node.__children) pending.push(child)
      }
    }
    removed.clear()
  }

  function clearNativeGeometry(node) {
    const pending = [node], seen = new Set()
    while (pending.length) {
      const current = pending.pop()
      if (!current || seen.has(current)) continue
      seen.add(current)
      current.__nativeGeometryObservers?.clear()
      pending.push(...(current.__children || []))
    }
  }

  /** 深拷贝节点（含子树）并推对应 ops；cloneNode 契约用。
   *  用闭包而非 this：Vue 会把 nodeOps 摊平后调用，this 绑定不可依赖。 */
  function cloneNodeInner(node) {
    if (!node) return null
    if (node.__tag === '#text') return makeText(node.__text)
    if (node.__tag === '#comment') return makeComment(node.__text)
    const el = makeElement(node.__tag, '')
    for (const [k, v] of Object.entries(node.attributes || {})) {
      if (k === 'src' && el.__resetImageSource) { el.setAttribute(k, v); continue }
      el.attributes[k] = v
      if (k === 'class') pushOp(`p${SEP_F}${el.__id}${SEP_F}class${SEP_F}${v}`)
    }
    for (const c of node.__children || []) {
      const cc = cloneNodeInner(c)
      if (cc) insertChild(cc, el, null)
    }
    return el
  }

  // ── RendererOptions（全量，11 必需 + 3 可选）──
  function setInnerHTML(el, content) {
    const html = String(content == null ? '' : content)
    if (el.innerHTML === html) return
    for (const child of [...el.__children]) {
      clearNativeGeometry(child)
      removeChild(child)
    }
    el.textContent = ''
    el.innerHTML = html
    insertHtmlFragment(html, el, null, {
      createElement: (tag, attrs) => makeElement(tag, attrs.trim()),
      createTextNode: (text) => makeText(text),
      insertChild,
    }, { sanitize: true })
  }

  const nodeOps = {
    // ① createElement(type, namespace?, isCustomizedBuiltIn?, vnodeProps?)
    createElement(tag, namespace, is, vnodeProps) {
      const el = makeElement(tag, '')
      el.__namespace = namespace || 'html'
      // <select multiple> 由 vnodeProps 传入（参考实现同语义）
      if (tag === 'select' && vnodeProps && vnodeProps.multiple != null) {
        el.multiple = !!vnodeProps.multiple
      }
      return el
    },

    // ② createText(text)
    createText(text) {
      return makeText(text)
    },

    // ③ createComment(text)  —— Vue 用注释做 v-if 分支锚点
    createComment(text) {
      return makeComment(text)
    },

    // ④ setText(node, text)
    setText(node, text) {
      node.__text = text
      pushOp(`s${SEP_F}${node.__id}${SEP_F}${text}`)
    },

    // ⑤ setElementText(node, text)  —— 覆盖式（清子后设文本）
    setElementText(el, text) {
      for (const child of [...el.__children]) {
        clearNativeGeometry(child)
        removeChild(child)
      }
      el.textContent = text == null ? '' : String(text)
      pushOp(`s${SEP_F}${el.__id}${SEP_F}${text}`)
    },

    // ⑥ insert(child, parent, anchor?)
    insert(child, parent, anchor) {
      insertChild(child, parent, anchor || null)
    },

    // ⑦ remove(child)
    remove(child) {
      clearNativeGeometry(child)
      removeChild(child)
    },

    // ⑧ parentNode(node)
    parentNode(node) {
      return node.__parent || null
    },

    // ⑨ nextSibling(node)
    nextSibling(node) {
      const parent = node.__parent
      if (!parent) return null
      const idx = parent.__children.indexOf(node)
      return idx >= 0 && idx + 1 < parent.__children.length
        ? parent.__children[idx + 1]
        : null
    },

    // ⑩ querySelector?(selector) —— 控件层无选择器引擎。Teleport 的字符串目标
    // （naive 浮层缺省 `'body'`）必须解析得到，否则整棵浮层子树不挂载；原生树
    // 只有一棵根，body/html/:root 都归到它，其余选择器不猜（恒 null）。
    querySelector(sel) {
      const s = String(sel || '').trim().toLowerCase()
      if (s === 'body' || s === 'html' || s === ':root') return getRoot ? getRoot() : null
      return null
    },

    // Scope attributes must reach the Rust tree as well as the DOM mirror.
    setScopeId(el, id) {
      if (el && el.setAttribute) el.setAttribute(id, '')
    },

    // ⑫ cloneNode?(node) —— insertStaticContent 的 start/end 复用快路径需要
    cloneNode(node) {
      return cloneNodeInner(node)
    },

    /**
     * ⑬ insertStaticContent?(content, parent, anchor, namespace, start?, end?)
     *
     * 契约要点（R3-B，逐条对齐 runtime-dom 参考实现）：
     * · content = 已编译模板的 **HTML 片段**（namespace='svg' 时是 svg 内层）
     * · 必须解析成**真实节点树**并插入 parent（anchor 之前）——不是文本化
     * · 返回 `[首节点, 尾节点]`，Vue 存进 n2.el/n2.anchor 供后续 anchor 定位
     * · start/end 非空 = Vue 复用了上次结果（DOM 侧走 cloneNode 快路径）；
     *   本实现每次重建（语义等价，无 innerHTML 缓存收益但正确）
     *
     * R3 两次失败的根因都在这条契约上：
     *   ① 当文本推给控件层 → 满屏原始标记
     *   ② 剥标签 → 面板结构没了（静态块本身就是可见结构）
     */
    insertStaticContent(content, parent, anchor, namespace, start, end) {
      const ctx = {
        createElement: (tag, attrSrc) => makeElement(tag, attrSrc),
        createTextNode: (text) => makeText(text),
        insertChild,
      }
      // svg 命名空间：content 是 svg 内层，需外层包 <svg> 再解（参考实现同语义）
      const raw = namespace === 'svg' ? `<svg>${content}</svg>` : String(content ?? '')
      const [first, last] = insertHtmlFragment(raw, parent, anchor || null, ctx)
      // namespace='svg' 时剥掉外层 wrapper（参考实现：把 wrapper 子节点提上来）
      if (namespace === 'svg' && first && first.__tag === 'svg') {
        const kids = first.__children.slice()
        for (const k of kids) {
          insertChild(k, parent, anchor || null)
        }
        removeChild(first)
        return [kids[0] || null, kids[kids.length - 1] || null]
      }
      return [first, last]
    },
  }

  // 对外只暴露三个口：Vue 要的 nodeOps、装载根、以及探针要的元素登记表。
  // 其余（makeElement/makeText/insertChild/removeChild/attachDomFace）是本模块
  // 内部协作件——原来一并导出过，五个入口收敛到 ops-core.js 后再无人从外部调用。
  return {
    nodeOps,
    makeRoot,
    byId,
    releaseRemoved,
    setInnerHTML,
  }
}
