// V 线 spike JS 侧：验证 @vue/runtime-core 的 createRenderer + Proxy 响应式
// 能在 QuickJS（rquickjs）里完整工作。由 esbuild 打包为 CJS，宿主 Rust eval 后
// 通过 globalThis.VLINE 的同步 API 驱动（微任务由 Rust 侧 execute_pending_job 泵出）。
import { createRenderer, ref, computed, watch, h } from 'vue'

const ops = []
let nodeId = 0

// patchProp：createRenderer 的必传项（与 nodeOps 并列），事件/属性全落 el.props
const patchProp = (el, key, _prev, next) => {
  ops.push(['patchProp', el.tag, key, String(next)])
  el.props[key] = next
}

// 自定义渲染器的 nodeOps：不碰 DOM，只记录操作序列 + 维护最小树结构
const nodeOps = {
  createElement: (tag) => {
    const n = { kind: 'el', tag, id: ++nodeId, children: [], text: null, props: {}, parent: null }
    ops.push(['createElement', tag, n.id])
    return n
  },
  createText: (text) => {
    const n = { kind: 'txt', id: ++nodeId, text, parent: null }
    ops.push(['createText', String(text)])
    return n
  },
  createComment: (text) => {
    const n = { kind: 'cmt', id: ++nodeId, text, parent: null }
    ops.push(['createComment', String(text)])
    return n
  },
  setText: (node, text) => {
    ops.push(['setText', node.id, String(text)])
    node.text = text
  },
  setElementText: (el, text) => {
    ops.push(['setElementText', el.tag, String(text)])
    el.text = text
  },
  insert: (child, parent, anchor) => {
    const label = (n) => (n.kind === 'el' ? n.tag : n.kind)
    ops.push(['insert', label(child), label(parent)])
    const arr = parent.children
    const i = anchor != null ? arr.indexOf(anchor) : -1
    if (i < 0) arr.push(child)
    else arr.splice(i, 0, child)
    child.parent = parent
  },
  remove: (child) => {
    const label = (n) => (n.kind === 'el' ? n.tag : n.kind)
    ops.push(['remove', label(child)])
    const p = child.parent
    if (p) {
      const i = p.children.indexOf(child)
      if (i >= 0) p.children.splice(i, 1)
    }
    child.parent = null
  },
  parentNode: (node) => node.parent,
  nextSibling: (node) => {
    const p = node.parent
    if (!p) return null
    const i = p.children.indexOf(node)
    return i >= 0 ? p.children[i + 1] ?? null : null
  },
  querySelector: () => null,
}

const { createApp } = createRenderer({ patchProp, ...nodeOps })

// 全局响应式状态 + computed + watch（全部走 Proxy 响应式）
const count = ref(0)
const doubled = computed(() => count.value * 2)
watch(count, (v) => {
  ops.push(['watch', String(v)])
})

// 根组件：setup + expose + emits + 子组件嵌套
const Counter = {
  name: 'Counter',
  emits: ['changed'],
  setup(_props, { emit, expose }) {
    expose({
      inc: () => {
        count.value++
        emit('changed', count.value)
      },
    })
    return () => h('button', { onClick: () => count.value++ }, `${count.value}/${doubled.value}`)
  },
}

const app = createApp({
  name: 'Root',
  render() {
    return h(Counter, { onChanged: (v) => ops.push(['emitted', String(v)]) })
  },
})

const container = { kind: 'el', tag: 'ROOT', id: ++nodeId, children: [], text: null, props: {}, parent: null }

const VLINE = {
  // 挂载（同步首帧），返回首帧 ops 快照并清空记录
  mount() {
    const frame = ops.splice(0)
    app.mount(container)
    return JSON.stringify(frame)
  },
  // 模拟点击 button（调用首帧记录下来的 onClick prop）
  click() {
    const btn = container.children[0]
    if (btn && btn.props && typeof btn.props.onClick === 'function') btn.props.onClick()
    else if (btn && btn.children[0] && typeof btn.children[0] === 'object') {
      // 兜底：onClick 可能落在 children vnode 上
    }
  },
  // 取当前 ops 增量（在 Rust 侧泵完微任务之后调用）
  take() {
    return JSON.stringify(ops.splice(0))
  },
  // 卸载
  unmount() {
    app.unmount()
  },
}

globalThis.VLINE = VLINE
