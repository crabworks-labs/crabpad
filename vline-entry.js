// V 线控件工具包入口（E5 议题 2.3）：Vue3 createRenderer → 结构化 ops。
//
// ops 协议（与 gui/src/vline/tree.rs 严格镜像）：
//   \x1e 分隔 op，\x1f 分隔字段；第一字段为操作码：
//   c  <id> <tag>       createElement
//   t  <id> <text>      createText
//   m  <id>             createComment
//   s  <id> <text>      setElementText / setText
//   i  <child> <parent> <anchor|->
//   r  <id>             remove
//   p  <id> <key> <val|->
//   y  <id> <key> <val>  styleProp（patchProp 的 style 对象逐键展开）
//
// id 由 JS 侧自增（container=1 起），Rust 用同一 id 空间做 arena 下标 + 事件回流。

import { createRenderer, h, ref, computed } from 'vue'

const SEP_OPS = '\x1e'
const SEP_F = '\x1f'
let ops = []
let nodeId = 0
const HANDLERS = new Map() // id → { key: fn }

const fmt = (v) => {
  if (typeof v === 'function' || v == null) return '-'
  return String(v)
}

const nodeOps = {
  createElement(tag) {
    const id = ++nodeId
    const el = { __id: id, __tag: tag, __children: [], __parent: null }
    ops.push(`c${SEP_F}${id}${SEP_F}${tag}`)
    return el
  },
  createText(text) {
    const id = ++nodeId
    ops.push(`t${SEP_F}${id}${SEP_F}${text}`)
    return { __id: id }
  },
  createComment() {
    const id = ++nodeId
    ops.push(`m${SEP_F}${id}`)
    return { __id: id }
  },
  setText(node, text) {
    ops.push(`s${SEP_F}${node.__id}${SEP_F}${text}`)
  },
  setElementText(el, text) {
    ops.push(`s${SEP_F}${el.__id}${SEP_F}${text}`)
  },
  insert(child, parent, anchor) {
    if (anchor) {
      const idx = parent.__children.indexOf(anchor)
      if (idx >= 0) parent.__children.splice(idx, 0, child)
      else parent.__children.push(child)
    } else {
      parent.__children.push(child)
    }
    child.__parent = parent
    ops.push(
      `i${SEP_F}${child.__id}${SEP_F}${parent.__id}${SEP_F}${anchor ? anchor.__id : '-'}`
    )
  },
  remove(child) {
    const parent = child.__parent
    if (parent) {
      const idx = parent.__children.indexOf(child)
      if (idx >= 0) parent.__children.splice(idx, 1)
    }
    child.__parent = null
    ops.push(`r${SEP_F}${child.__id}`)
  },
  parentNode(node) {
    return node.__parent || null
  },
  nextSibling(node) {
    const parent = node.__parent
    if (!parent) return null
    const idx = parent.__children.indexOf(node)
    return idx >= 0 && idx + 1 < parent.__children.length
      ? parent.__children[idx + 1]
      : null
  },
  querySelector() {
    return null
  },
}

const patchProp = (node, key, prev, next) => {
  if (key === 'style' && next && typeof next === 'object') {
    for (const k in next) {
      ops.push(`y${SEP_F}${node.__id}${SEP_F}${k}${SEP_F}${fmt(next[k])}`)
    }
  } else if (key.startsWith('on')) {
    if (!HANDLERS.has(node.__id)) HANDLERS.set(node.__id, {})
    HANDLERS.get(node.__id)[key] = next
    ops.push(`p${SEP_F}${node.__id}${SEP_F}${key}${SEP_F}-`)
  } else {
    ops.push(`p${SEP_F}${node.__id}${SEP_F}${key}${SEP_F}${fmt(next)}`)
  }
}

const renderer = createRenderer({ patchProp, ...nodeOps })

// —— 演示组件：计数器（首帧 + 点击回流自证）——
const Counter = {
  setup() {
    const count = ref(0)
    const doubled = computed(() => count.value * 2)
    const inc = () => {
      count.value++
    }
    return { count, doubled, inc }
  },
  render() {
    const { count, doubled, inc } = this
    return h(
      'panel',
      {
        style: {
          width: '100%',
          height: '100%',
          background: '#101628',
          padding: '24px',
          flexDirection: 'column',
          justifyContent: 'center',
          alignItems: 'center',
          gap: '12px',
        },
      },
      [
        h('label', { style: { color: '#e8eaf2', fontSize: '22px' } },
          `计数 ${count} ×2 = ${doubled}`),
        h('button', {
          style: {
            background: '#3b82f6',
            color: '#ffffff',
            padding: '10px 28px',
            fontSize: '18px',
          },
          onClick: inc,
        }, '+1'),
        // 图像通道自证（第十一批）：真实 PNG 字节内联为 data URL，**只声明宽 48px**，
        // 高由解码出来的内禀比例（1×1 → 48px）补齐 —— 一次覆盖 src 解析、解码请求、
        // 内禀补全、图集装箱、GPU 采样五环。目检见 --vline 窗口与 --shot-vline 出图。
        h('img', {
          src: 'data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP4z8DwHwAFAAH/VscvDQAAAABJRU5ErkJggg==',
          style: { width: '48px' },
        }),
        h('label', { style: { color: '#7b93a0', fontSize: '13px' } },
          'Vue3 + QuickJS + Taffy + wgpu'),
      ]
    )
  },
}

const app = renderer.createApp(Counter)
const container = { __id: 1, __tag: 'ROOT', __children: [], __parent: null }

const VLINE = {
  mount() {
    ops.push(`c${SEP_F}1${SEP_F}ROOT`);
    nodeId = 1; // ROOT 占 id=1：此后 Vue createElement 自增从 2 起，避免与容器撞号
    app.mount(container);
    return ops.join(SEP_OPS) // 首帧（Rust 侧随后 take 消费）
  },
  tap(id) {
    const hs = HANDLERS.get(id)
    if (!hs) return 0
    let n = 0
    for (const key in hs) {
      try {
        hs[key]()
      } catch (e) {
        /* 单 handler 失败不阻断其余（对应 Rust 侧单插件失败隔离语义） */
      }
      n++
    }
    return n
  },
  take() {
    if (!ops.length) return ''
    const s = ops.join(SEP_OPS)
    ops.length = 0
    return s
  },
  unmount() {
    app.unmount()
    return ops.join(SEP_OPS)
  },
}

globalThis.VLINE = VLINE