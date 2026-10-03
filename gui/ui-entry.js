// V 线真实组件适配入口（E5 22 组件第一批）：MessageBox 全链路试点。
//
// 断言目标（「UI 端不重写」的第一块试金石）：te/ui/src/components/MessageBox.vue
// **源码零改动**，经 @vue/compiler-sfc 编译 + createRenderer 自定义渲染器，
// 在 QuickJS + Taffy + wgpu 下完成 打开弹窗 → 渲染 → 点击按钮 → 关闭弹窗 闭环。
// 依赖面：vue 运行时 + MessageBox.vue + msgbox.ts + i18n.ts（全纯逻辑，零桥零 DOM）。
//
// ops 协议与 vline-entry.js 完全同构（\x1e 分隔 op / \x1f 分隔字段）。

import './host-shims.js'
import { createRenderer, h, nextTick } from 'vue'
import MessageBox from 'D:/cache/code_agent/workspace/te/ui/src/components/MessageBox.vue'
import { msgState, confirmBox } from 'D:/cache/code_agent/workspace/te/ui/src/msgbox'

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
    // 最小 DOM 表面（组件源码零改动的前提）：模板 ref 拿到的元素对象需具备
    // DOM 互操作方法——focus 为无操作（QuickJS 侧无焦点栈，控件层第一批不做
    // 焦点管理），add/removeEventListener 同为空壳（on* 属性已走 patchProp）。
    const el = {
      __id: id,
      __tag: tag,
      __children: [],
      __parent: null,
      focus() {},
      addEventListener() {},
      removeEventListener() {},
    }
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

// 控件层适配：DOM Transition（依赖 transitionend/style 计算）退化为直通——
// v-if 切换语义保留、过渡动画类名忽略（控件层第一批不实现动画）。
// app.component 注册覆盖内置同名组件（配合 build-ui.cjs
// isBuiltInComponent:()=>false 让 isProd 编译也走注册表）。
// name/mode 声明为 props 消除「不可继承属性传给 fragment 根」告警；
// 后续组件用到更多 Transition 属性（appear/duration/class*）时在此补齐。
const NoopTransition = {
  props: ['name', 'mode'],
  setup(props, { slots }) {
    return () => (slots.default ? slots.default() : null)
  },
}

const app = renderer.createApp(MessageBox)
app.component('Transition', NoopTransition)
// 渲染期错误收集（QuickJS 无 stderr 观感，经 diag 暴露给 Rust 冒烟断言）
let lastError = ''
let lastWarn = ''
app.config.errorHandler = (e) => {
  lastError = String((e && e.stack) || e)
}
app.config.warnHandler = (m) => {
  lastWarn = String(m)
}
const container = { __id: 1, __tag: 'ROOT', __children: [], __parent: null }

const VLINE = {
  mount() {
    ops.push(`c${SEP_F}1${SEP_F}ROOT`)
    nodeId = 1 // ROOT 占 id=1（血训：不设会让 Vue createElement 复用 id=1 覆盖 ROOT）
    app.mount(container)
    return ops.join(SEP_OPS) // 首帧（Rust 侧随后 take 消费）
  },
  // 打开一个 danger 确认弹窗（isConfirm 双按钮 + 缺省标题「警告」）
  openConfirm() {
    confirmBox('确定要删除所选文件吗？', { danger: true })
  },
  // 打开弹窗 + nextTick flush（诊断探针：返回 Promise<ops>，node 侧 await 验证
  // flush 时机；QuickJS 宿主经 drain_jobs 泵微任务后 take 等价）
  openAndFlush() {
    confirmBox('确定要删除所选文件吗？', { danger: true })
    return nextTick().then(() => ops.join(SEP_OPS))
  },
  // 状态诊断（冒烟断言/Rust 侧对账用）：弹窗是否打开 + 标题 + 渲染期错误
  diag() {
    return JSON.stringify({
      open: msgState.current !== null,
      title: msgState.current ? (msgState.current.title || '') : '',
      message: msgState.current ? msgState.current.message : '',
      error: lastError,
      warn: lastWarn,
    })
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
