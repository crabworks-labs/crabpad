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
// 本模块只负责「DOM 面 → ops 流」的翻译；ops 由控件层（src/vline/tree.rs）replay 成树。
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

/**
 * 把 HTML 片段解析成节点树并插入 parent（anchor 之前）。
 *
 * 返回 [首节点, 尾节点]；空片段返回 [null, null]（Vue 允许，patchStaticNode 用）。
 *
 * @param ctx { createElement, createTextNode, insertChild }
 */
function insertHtmlFragment(content, parent, anchor, ctx) {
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

/** 向一个假 DOM 元素派发事件：两条注册通道都要叫醒（浏览器语义）。
 *
 *  · `__listeners[type]` —— 指令注册（`vModelText`/`vModelSelect` 在 created 里
 *    `addEventListener`，不走 props）
 *  · `handlers` 表里的 `on<Type>` —— 模板 `@input`/`@click`/…（patchProp 登记）
 *
 * 宿主合成入口（`inputSet`/`selectPick`/`tap`/`key`）都必须经这里，各叫一半会
 *  让「用了 v-model 的框正常、用了 `:value`+`@input` 的框恒空」这类半边盲区复发。
 *  返回真正被调用的 handler 数（0 = 该节点没挂这个事件），供入口决定 no-op。 */
export function dispatchDomEvent(el, e, handlers) {
  if (!el || !e || !e.type) return 0
  if (!e.target) e.target = el
  if (!e.currentTarget) e.currentTarget = el
  if (typeof e.preventDefault !== 'function') {
    e.preventDefault = () => { e.defaultPrevented = true }
  }
  if (e.defaultPrevented === undefined) e.defaultPrevented = false
  if (typeof e.stopPropagation !== 'function') e.stopPropagation = () => {}
  if (typeof e.stopImmediatePropagation !== 'function') e.stopImmediatePropagation = () => {}
  let fired = 0
  // 一个 handler 抛错不影响其余（真实浏览器逐 listener 隔离），错误挂到事件上
  // 由入口记进 diag——吞掉的话「点了没反应」永远查不出方向。
  const fire = (fn) => {
    try {
      fn.call(el, e)
      fired += 1
    } catch (err) {
      if (!e.__vlineErrors) e.__vlineErrors = []
      e.__vlineErrors.push(String((err && err.stack) || err))
    }
  }
  for (const fn of ((el.__listeners ? el.__listeners[e.type] : null) || []).slice()) {
    if (typeof fn === 'function') fire(fn)
  }
  const props = handlers && handlers.get(el.__id)
  if (props) {
    const key = 'on' + e.type.charAt(0).toUpperCase() + e.type.slice(1)
    for (const fn of handlerFns(props[key])) fire(fn)
  }
  return fired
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

/** Vue patchProp（各入口共用的一份，替代此前四份内联实现）。
 *
 * 与 runtime-dom 的语义差都在「假 DOM 没有的东西」上：
 * · value/selected/checked/disabled 走 props 而非 attribute，必须同步到元素面，
 *   否则 v-model 读到的是陈旧值（静默错值，不报错）。
 * · class 在元素面留一份 `__className`，宿主探针（VLINE.inputs 按 className
 *   定位）才找得到动态绑定的控件。
 * · style 逐声明 diff：Vue 传下来的可能是对象/字符串/数组混合，一律归一成
 *   kebab 映射后与元素当前样式表比对，缺席的撤（`-`）、变化的写。
 */
export function createPatchProp(opts) {
  const { SEP_F, pushOp, handlers, fmt } = opts
  return (node, key, prev, next) => {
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
      node.__className = next == null ? '' : String(next)
      node.__class = node.__className
    }
    if (key === 'style') {
      const map = normalizeStyleValue(next)
      const current = node.__styleStore || {}
      for (const k in current) {
        if (!(k in map)) pushOp(`y${SEP_F}${node.__id}${SEP_F}${k}${SEP_F}-`)
      }
      for (const k in map) {
        const v = styleString(k, map[k])
        if (v === '' || v === current[k]) continue
        pushOp(`y${SEP_F}${node.__id}${SEP_F}${k}${SEP_F}${v}`)
      }
    } else if (key.startsWith('on')) {
      if (!handlers.has(node.__id)) handlers.set(node.__id, {})
      handlers.get(node.__id)[key] = next
      pushOp(`p${SEP_F}${node.__id}${SEP_F}${key}${SEP_F}-`)
    } else {
      pushOp(`p${SEP_F}${node.__id}${SEP_F}${key}${SEP_F}${fmt(next)}`)
    }
    // prev 只用于 Vue 的调用契约；本实现以元素当前样式表为 diff 基准（更准：
    // el.style 直写（v-show/vueuc Follower）不经过这里，prev 会漏掉它们）。
    void prev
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
  /** M3.2：id → 元素（select 控件寻址用）。id 不复用，摘除也不删——
   *  Vue 可能先 remove 再 insert 同一元素（move），删表会让它「隐身」。 */
  const byId = new Map()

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
      const name = cssName(String(key))
      if (name === 'cssText') {
        for (const part of String(value || '').split(';')) {
          const i = part.indexOf(':')
          if (i > 0) write(part.slice(0, i).trim(), part.slice(i + 1).trim())
        }
        return
      }
      if (value == null || value === '') {
        if (!(name in store)) return
        delete store[name]
        pushOp(`y${SEP_F}${el.__id}${SEP_F}${name}${SEP_F}-`)
        return
      }
      const v = styleString(name, value)
      if (v === '') return
      if (store[name] === v) return
      store[name] = v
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
    el.__rect = null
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
    el.scrollTo = () => {}
    // 程序性聚焦 = 一条 q op（宿主在下一帧激活表单焦点/光标）。真实 DOM 的
    // focus 不在 DOM 树上，用 op 通道送出去，语义等价且不污染节点 diff。
    el.focus = () => {
      if (el.__tag === 'input' || el.__tag === 'textarea' || el.__tag === 'select') {
        pushOp(`q${SEP_F}${el.__id}`)
      }
    }
    el.blur = () => {}
    el.classList = {
      // 类名真源是 patchProp 的 `class` 属性（规则表吃它）；这里只服务
      // naive/vueuc 的运行时类名（滚动禁用态等），不参与 CSS。
      add(...cs) {
        for (const c of cs) {
          if (!c) continue
          if (!el.__class.split(/\s+/).includes(c)) el.__class += (el.__class ? ' ' : '') + c
        }
      },
      remove(...cs) {
        el.__class = el.__class.split(/\s+/).filter((x) => x && !cs.includes(x)).join(' ')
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
      // 按值去重（见文件头：不去重则浮层收敛循环永不结束）。空串也要落 op——
      // `[v-overlap]` 这类「存在性」属性选择器靠它判定，`-` 才是移除。
      if (el.attributes[k] === value) return
      el.attributes[k] = value
      if (k === 'class') {
        el.__className = value
        el.__class = value
      }
      pushOp(`p${SEP_F}${el.__id}${SEP_F}${k}${SEP_F}${fmt(value)}`)
    }
    el.removeAttribute = (k) => {
      if (!(k in el.attributes)) return
      delete el.attributes[k]
      pushOp(`p${SEP_F}${el.__id}${SEP_F}${k}${SEP_F}-`)
    }
    el.getAttribute = (k) => (k in el.attributes ? el.attributes[k] : null)
    el.hasAttribute = (k) => k in el.attributes
    el.appendChild = (c) => {
      el.__children.push(c)
      c.__parent = el
    }
    el.removeChild = (c) => {
      const i = el.__children.indexOf(c)
      if (i >= 0) el.__children.splice(i, 1)
    }
    // M3.2：真实监听器登记。Vue 的 vModelSelect 在指令 created 里用
    // addEventListener(el,'change',…) 注册（不走 props），selectPick 必须能
    // 合成 change 事件把它叫醒，否则选中项永远回不到 model。
    el.__listeners = {}
    el.addEventListener = (key, fn) => {
      if (typeof fn !== 'function') return
      const list = el.__listeners[key] || (el.__listeners[key] = [])
      if (!list.includes(fn)) list.push(fn)
    }
    el.removeEventListener = (key, fn) => {
      const list = el.__listeners[key]
      if (!list) return
      const i = list.indexOf(fn)
      if (i >= 0) list.splice(i, 1)
    }
    el.dispatchEvent = (ev) => {
      const e = ev || {}
      dispatchDomEvent(el, e, handlers)
      return !e.defaultPrevented
    }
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
    el.setSelectionRange = () => {}
    el.select = () => {}
    // 尺寸读 `__rect`（Follower 的 flip/宽度对齐判定要用）；`scrollLeft/scrollTop`
    // 保持可写数据属性——滚动权威在 Rust（M3.4），JS 写它只是暂存。
    Object.defineProperties(el, {
      nodeType: { get: () => 1 },
      parentNode: { get: () => el.__parent || null },
      parentElement: {
        get: () => (isElementNode(el.__parent) ? el.__parent : null),
      },
      nextSibling: { get: () => siblingOf(el, false) },
      nextElementSibling: { get: () => siblingOf(el, true) },
      offsetWidth: { get: () => (el.__rect ? el.__rect[2] : 0) },
      offsetHeight: { get: () => (el.__rect ? el.__rect[3] : 0) },
      clientWidth: { get: () => (el.__rect ? el.__rect[2] : 0) },
      clientHeight: { get: () => (el.__rect ? el.__rect[3] : 0) },
      scrollWidth: { get: () => (el.__rect ? el.__rect[2] : 0) },
      scrollHeight: { get: () => (el.__rect ? el.__rect[3] : 0) },
    })
    el.scrollLeft = 0
    el.scrollTop = 0
    el.__class = ''
    el.__className = ''
    el.style = createStyleFace(el)
    el.options = []
    el.selectedIndex = -1
    el.value = ''
    el.valueAsNumber = 0
    el.checked = false
    el.disabled = false
    el.textContent = ''
    el.innerHTML = ''
    el.tabIndex = 0
    el.dataset = {}
    el.attributes = {}
    el.tagName = String(el.__tag || '').toUpperCase()
    // v-model 的 beforeUpdate 钩子会读 getRootNode（判断 activeElement 是否在
    // 文档内）。假 DOM 没有 document，返回自身即可：后续 instanceof 桩类为
    // false，directive 跳过焦点分支正常回写 value。
    el.getRootNode = () => el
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
        if (k === 'class') el.__className = v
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
    if (el.__className) pushOp(`p${SEP_F}${id}${SEP_F}class${SEP_F}${el.__className}`)
    if (el.__styleSrc) {
      // 静态 style 必须逐声明走 y op：p style 只会存成无意义的属性串，样式不生效。
      for (const [k, v] of parseStyleDecls(el.__styleSrc)) {
        pushOp(`y${SEP_F}${id}${SEP_F}${k}${SEP_F}${v}`)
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
    return makeElement(tag, '')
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
      __parent: null,
      nodeType: 3,
      textContent: String(text == null ? '' : text),
      get parentNode() {
        return this.__parent || null
      },
      get nextSibling() {
        return siblingOf(this, false)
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
      __parent: null,
      nodeType: 8,
      textContent: '',
      get parentNode() {
        return this.__parent || null
      },
      get nextSibling() {
        return siblingOf(this, false)
      },
    }
  }

  /** 把 child 插到 parent（anchor 之前），并推 insert op */
  function insertChild(child, parent, anchor) {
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
    pushOp(`r${SEP_F}${child.__id}`)
  }

  /** 深拷贝节点（含子树）并推对应 ops；cloneNode 契约用。
   *  用闭包而非 this：Vue 会把 nodeOps 摊平后调用，this 绑定不可依赖。 */
  function cloneNodeInner(node) {
    if (!node) return null
    if (node.__tag === '#text') return makeText(node.__text)
    if (node.__tag === '#comment') return makeComment(node.__text)
    const el = makeElement(node.__tag, '')
    for (const [k, v] of Object.entries(node.attributes || {})) {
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
      el.__children.length = 0
      el.textContent = text == null ? '' : String(text)
      pushOp(`s${SEP_F}${el.__id}${SEP_F}${text}`)
    },

    // ⑥ insert(child, parent, anchor?)
    insert(child, parent, anchor) {
      insertChild(child, parent, anchor || null)
    },

    // ⑦ remove(child)
    remove(child) {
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

    // ⑪ setScopeId?(el, id) —— SFC scope 属性（新架构无 CSS 作用域，仅登记）
    setScopeId(el, id) {
      if (el && el.attributes) el.attributes[id] = ''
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
        return [first.__children[0] || null, last]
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
  }
}
