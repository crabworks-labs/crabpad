// Vue RendererOptions 完整实现（R3-B 专项）——见文件头说明。
//
// 与 dom-ops.js 的分工：本文件是「Vue 接口面 → ops 流」的完整翻译层；
// dom-ops.js 只负责 HTML 片段解析（insertStaticContent 用）。
//
// 用法：
//   const { renderer, nodeOps } = createDomOps({ SEP_F, pushOp, handlers })
//   const r = createRenderer({ patchProp, ...nodeOps })

import { insertHtmlFragment } from './dom-ops.js'

/**
 * @param opts.SEP_F    字段分隔符（\x1f）
 * @param opts.pushOp   (opString) => void  —— 推一条 op
 * @param opts.handlers Map<id, {[eventKey]: fn}> —— 事件 handler 登记表
 * @param opts.fmt      (v) => string  —— prop 值字符串化
 */
export function createDomOps(opts) {
  const { SEP_F, pushOp, handlers, fmt } = opts
  let nodeId = 0

  /** 元素的最小 DOM 面。
   *
   *  几何权威在 Rust 控件层（taffy）：querySelector 恒 null、getBoundingClientRect 恒 0
   *  ——真实组件都有 `if (!el) return` 守卫，自然降级为「JS 不做几何操作」。
   *  绝不返回假几何：假元素会给 scrollTo 传 0，产生错误滚动。
   */
  function attachDomFace(el) {
    el.querySelector = () => null
    el.querySelectorAll = () => []
    el.getBoundingClientRect = () => ({
      left: 0, top: 0, right: 0, bottom: 0, width: 0, height: 0, x: 0, y: 0,
    })
    el.scrollTo = () => {}
    el.focus = () => {}
    el.blur = () => {}
    el.classList = {
      add() {},
      remove() {},
      toggle() {},
      contains: () => false,
    }
    el.setAttribute = (k, v) => {
      el.attributes[k] = String(v)
    }
    el.removeAttribute = (k) => {
      delete el.attributes[k]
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
    el.addEventListener = () => {}
    el.removeEventListener = () => {}
    el.dispatchEvent = () => true
    el.contains = () => false
    el.closest = () => null
    el.matches = () => false
    el.scrollIntoView = () => {}
    el.setSelectionRange = () => {}
    el.select = () => {}
    el.clientWidth = 0
    el.clientHeight = 0
    el.scrollLeft = 0
    el.scrollTop = 0
    el.style = {}
    el.options = []
    el.selectedIndex = -1
    el.value = ''
    el.checked = false
    el.disabled = false
    el.textContent = ''
    el.innerHTML = ''
    el.tabIndex = 0
    el.dataset = {}
    el.attributes = {}
    el.tagName = String(el.__tag || '').toUpperCase()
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
    // 静态片段里的属性（class/style 等）转成 prop ops，让控件层拿到样式类
    if (attrSrc) {
      for (const [k, v] of parseAttrPairs(attrSrc)) {
        el.attributes[k] = v
        if (k === 'class') el.__className = v
        if (k === 'style') el.__styleSrc = v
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
    if (el.__styleSrc) pushOp(`p${SEP_F}${id}${SEP_F}style${SEP_F}${el.__styleSrc}`)
    return el
  }

  /** 建文本节点（推 t op） */
  function makeText(text) {
    const id = ++nodeId
    pushOp(`t${SEP_F}${id}${SEP_F}${text}`)
    return { __id: id, __text: text, __tag: '#text' }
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
    if (node.__tag === '#comment') {
      const id = ++nodeId
      pushOp(`m${SEP_F}${id}`)
      return { __id: id, __text: node.__text, __tag: '#comment' }
    }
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
      const id = ++nodeId
      pushOp(`m${SEP_F}${id}`)
      return { __id: id, __text: text, __tag: '#comment' }
    },

    // ④ setText(node, text)
    setText(node, text) {
      node.__text = text
      pushOp(`s${SEP_F}${node.__id}${SEP_F}${text}`)
    },

    // ⑤ setElementText(node, text)  —— 覆盖式（清子后设文本）
    setElementText(el, text) {
      el.__children.length = 0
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

    // ⑩ querySelector?(selector) —— 控件层无选择器引擎，恒 null（组件均有守卫）
    querySelector() {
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

  return { nodeOps, makeElement, makeText, insertChild, removeChild, attachDomFace }
}

/** 解析属性串为 [name, value] 对（insertStaticContent 的片段属性用） */
function parseAttrPairs(s) {
  const out = []
  const re = /([^\s=/]+)(?:\s*=\s*(?:"([^"]*)"|'([^']*)'|([^\s"'>]+)))?/g
  let m
  while ((m = re.exec(s)) !== null) {
    out.push([m[1], m[2] ?? m[3] ?? m[4] ?? ''])
  }
  return out
}
