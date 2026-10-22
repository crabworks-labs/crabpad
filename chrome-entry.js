// R1-C：真实 chrome 入口（替换 App 骨架期的 JS 占位三件套）。
//
// 与 app-entry.js 的分工：
//   app-entry.js = App 骨架期产物（chrome 用 JS 自写占位 + overlay 装载），保留作回归基线
//   chrome-entry.js = 本轮产物——**真实 MenuBar.vue / TabBar.vue / StatusBar.vue**
//
// 架构（MONACO 已按设计丢弃后的正确分工）：
//   · 真实前端组件只负责 chrome 呈现与交互（菜单/标签/状态栏）——它们经真实
//     bridge/client 发命令（chrome.webview shim 承接），经真实 stores 读状态
//   · 文档模型在 Rust 侧（monaco-shim 的 __kb 桥把 ITextModel 转发给 rope）
//   · 编辑器视口仍由 Rust 直接绘制（tag editorarea 由控件层留给 Rust 画编辑表面）
//
// ops 协议与 app-entry.js / vline-entry.js 同构（\x1e 分 op / \x1f 分字段），
// 控件层（vline/tree.rs）零改动消费。
//
// 样式纪律（sheet.rs 受控规则）：真实组件的 class 名需在 sheet.rs 有对应规则才
// 出视觉——未登记的 class 静默忽略（本轮 R1-C 先跑通结构，样式补全见 R1-F）。

import './host-shims.js'
import './monaco-shim.js'
import { createRenderer, h, reactive } from 'vue'
import { createPinia, setActivePinia } from 'pinia'

// —— 真实三件套（源码零改动）——
import MenuBar from 'D:/cache/code_agent/workspace/te/ui/src/components/MenuBar.vue'
import TabBar from 'D:/cache/code_agent/workspace/te/ui/src/components/TabBar.vue'
import StatusBar from 'D:/cache/code_agent/workspace/te/ui/src/components/StatusBar.vue'

import { msgState, confirmBox, settleMsgBox } from 'D:/cache/code_agent/workspace/te/ui/src/msgbox'
import { useUi } from 'D:/cache/code_agent/workspace/te/ui/src/stores/ui'
import { useDocuments } from 'D:/cache/code_agent/workspace/te/ui/src/stores/documents'
import { useSettings } from 'D:/cache/code_agent/workspace/te/ui/src/stores/settings'

const SEP_OPS = '\x1e'
const SEP_F = '\x1f'
let ops = []
let nodeId = 0
const HANDLERS = new Map()
const ACTS = []
let lastError = ''
let lastWarn = ''

const fmt = (v) => (typeof v === 'function' || v == null ? '-' : String(v))
function act(name, arg) {
  ACTS.push({ name, arg: arg == null ? '' : String(arg) })
}

const nodeOps = {
  createElement(tag) {
    const id = ++nodeId
    const el = { __id: id, __tag: tag, __children: [], __parent: null }
    // 元素级 DOM 查询面（R1-C）：真实组件在 watch/onMounted 里做几何测量
    //（TabBar 活动标签居中用 c.querySelector('.tab.active') + getBoundingClientRect）。
    // 本架构下**几何权威在 Rust 控件层**（taffy layout），JS 侧拿不到真实 DOM——
    // 故查询恒返回 null：组件里的 `if (!el) return` 守卫即自然降级为「JS 不滚动」，
    // 居中滚动改由控件层按 layout rect 实现（R1-F）。绝不返回假元素——
    // 假元素会让 getBoundingClientRect 返回 0 几何，产生错误的 scrollTo 调用。
    el.querySelector = () => null
    el.querySelectorAll = () => []
    el.getBoundingClientRect = () => ({
      left: 0,
      top: 0,
      right: 0,
      bottom: 0,
      width: 0,
      height: 0,
      x: 0,
      y: 0,
    })
    el.scrollTo = () => {}
    el.focus = () => {}
    el.blur = () => {}
    el.classList = { add() {}, remove() {}, toggle() {}, contains: () => false }
    el.setAttribute = () => {}
    el.removeAttribute = () => {}
    el.appendChild = () => {}
    el.removeChild = () => {}
    el.addEventListener = () => {}
    el.removeEventListener = () => {}
    el.dispatchEvent = () => true
    el.clientWidth = 0
    el.clientHeight = 0
    el.scrollLeft = 0
    el.scrollTop = 0
    el.style = {}
    ops.push(`c${SEP_F}${id}${SEP_F}${tag}`)
    return el
  },
  createText(text) {
    const id = ++nodeId
    ops.push(`t${SEP_F}${id}${SEP_F}${text}`)
    return { __id: id, __text: text }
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
    ops.push(`i${SEP_F}${child.__id}${SEP_F}${parent.__id}${SEP_F}${anchor ? anchor.__id : '-'}`)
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
    return idx >= 0 && idx + 1 < parent.__children.length ? parent.__children[idx + 1] : null
  },
  querySelector() {
    return null
  },
}

const patchProp = (node, key, prev, next) => {
  if (key === 'style') {
    if (prev && typeof prev === 'object') {
      for (const k in prev) {
        if (!next || typeof next !== 'object' || !(k in next)) {
          ops.push(`y${SEP_F}${node.__id}${SEP_F}${k}${SEP_F}-`)
        }
      }
    }
    if (next && typeof next === 'object') {
      for (const k in next) {
        ops.push(`y${SEP_F}${node.__id}${SEP_F}${k}${SEP_F}${fmt(next[k])}`)
      }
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

/** Transition 空实现（sheet 层不做动画；与 app-entry 同款血训：isProd 编译会把
 *  <Transition> 直连 vue 内置组件，故 build 侧 isBuiltInComponent 恒 false） */
const NoopTransition = {
  props: ['name', 'mode'],
  setup(props, { slots }) {
    return () => (slots.default ? slots.default() : null)
  },
}

const appState = reactive({
  scale: 1,
})

const px = (n) => Math.round(n * appState.scale)

/** ChromeRoot：真实三带（菜单/标签/状态栏）+ 编辑器留白区（Rust 画编辑表面）。
 *
 * tag 契约（控件层 tree.find_by_tag 消费）：
 *   menubar / tabbar / statusbar / editorarea —— Rust 按三带 rect 推编辑器视口 */
const ChromeRoot = {
  setup() {
    return { appState, px }
  },
  render() {
    return h(
      'panel',
      { class: 'app-root', style: { width: '100%', height: '100%', flexDirection: 'column' } },
      [
        h('menubar', { class: 'crab-menubar', style: { width: '100%', flexShrink: 0 } }, [
          h(MenuBar),
        ]),
        h('tabbar', { class: 'crab-tabbar', style: { width: '100%', flexShrink: 0 } }, [h(TabBar)]),
        h('editorarea', { class: 'app-editor-area', style: { width: '100%', flexGrow: 1 } }),
        h('statusbar', { class: 'crab-statusbar', style: { width: '100%', flexShrink: 0 } }, [
          h(StatusBar),
        ]),
      ],
    )
  },
}

/** 对话框宿主（MessageBox 常挂；msgState 驱动） */
const DialogRoot = {
  setup() {
    return { msgState }
  },
  render() {
    return h('panel', { class: 'dialog-root', style: { width: '100%', height: '100%' } }, [
      h(MessageBoxMount),
    ])
  },
}

let app = null
let mode = ''
const container = { __id: 1, __tag: 'ROOT', __children: [], __parent: null }
let pinia = null

function makeApp(root) {
  const a = renderer.createApp(root)
  a.component('Transition', NoopTransition)
  a.config.errorHandler = (e) => {
    lastError = String((e && e.stack) || e)
  }
  a.config.warnHandler = (m) => {
    lastWarn = String(m)
  }
  if (!pinia) {
    pinia = createPinia()
    setActivePinia(pinia)
  }
  a.use(pinia)
  return a
}

/** 懒装载 MessageBox（dialog overlay 用；避免 chrome 形态白挂一个常量组件） */
let MessageBoxMount = null
import MessageBox from 'D:/cache/code_agent/workspace/te/ui/src/components/MessageBox.vue'
MessageBoxMount = MessageBox

const VLINE = {
  /** chrome 形态装载（真实三件套） */
  mount(_name, propsJson) {
    mode = 'chrome'
    Object.assign(appState, JSON.parse(propsJson || '{}'))
    // 真实 store 需要 active pinia——在挂载前建好，组件 setup 期即可用
    if (!pinia) {
      pinia = createPinia()
      setActivePinia(pinia)
    }
    app = makeApp(ChromeRoot)
    ops.push(`c${SEP_F}1${SEP_F}ROOT`)
    nodeId = 1
    app.mount(container)
    return ops.join(SEP_OPS)
  },
  /** 宿主推送 app 状态（真实 store 驱动 chrome，这里只透传 scale 等宿主侧量） */
  setProps(json) {
    Object.assign(appState, JSON.parse(json))
  },
  /** 宿主 → JS 动作 */
  act(json) {
    const o = JSON.parse(json)
    if (o.name === 'ui.clickAway') {
      appState.__clickAway = (appState.__clickAway || 0) + 1
    }
  },
  /** 宿主请求确认弹窗（真实 msgbox 链） */
  ask(json) {
    const o = JSON.parse(json)
    confirmBox(o.message, { title: o.title, danger: o.danger === true }).then((ok) => {
      act('answer', JSON.stringify({ tag: o.tag, ok }))
    })
  },
  esc() {
    settleMsgBox(false)
  },
  /** JS → 宿主事件队列 */
  drainActs() {
    if (!ACTS.length) return '[]'
    const s = JSON.stringify(ACTS.slice())
    ACTS.length = 0
    return s
  },
  /** 桥探针：排空出站队列 */
  takeOutbound() {
    if (!globalThis.__vlineOut || !globalThis.__vlineOut.length) return '[]'
    const s = JSON.stringify(globalThis.__vlineOut.slice())
    globalThis.__vlineOut.length = 0
    return s
  },
  /** 桥探针：派发宿主回包给真实 client 监听器 */
  pushHost(json) {
    const obj = typeof json === 'string' ? JSON.parse(json) : json
    let n = 0
    for (const fn of globalThis.__vlineInHandlers || []) {
      try {
        fn({ data: obj })
        n++
      } catch (e) {
        lastError = String((e && e.stack) || e)
      }
    }
    return n
  },
  /** 驱动到期定时器（documents 嗅探防抖等；宿主每帧调） */
  tick() {
    return typeof globalThis.__monacoShimTick === 'function' ? globalThis.__monacoShimTick() : 0
  },
  /** 真实 store 探针（冒烟/单测对账：不经 DOM 直接读真实 store 状态） */
  probeStore(what) {
    try {
      const docs = useDocuments()
      const ui = useUi()
      const settings = useSettings()
      switch (what) {
        case 'tabs':
          return JSON.stringify(docs.tabs.map((t) => ({ id: t.id, title: t.title, dirty: t.dirty })))
        case 'active':
          return JSON.stringify({ index: docs.activeIndex, id: docs.activeTab ? docs.activeTab.id : null })
        case 'count':
          return String(docs.tabs.length)
        case 'theme':
          return String(settings.editor.theme)
        case 'ui':
          return JSON.stringify({ workspace: ui.workspaceVisible, preview: ui.previewVisible })
        case 'newTab':
          docs.newTab()
          return 'ok'
        default:
          return 'null'
      }
    } catch (e) {
      return 'ERR: ' + String((e && e.message) || e)
    }
  },
  diag() {
    return JSON.stringify({
      mode,
      acts: ACTS.length,
      outbound: (globalThis.__vlineOut || []).length,
      listeners: (globalThis.__vlineInHandlers || []).length,
      error: lastError,
      warn: lastWarn,
    })
  },
  /** 热修 §13：按事件类型派发一个 handler（arg='{"type":"click","x":..,"y":..}'，
   *  缺省 click）。旧实现跑遍该节点所有 on*，把只挂 mouseenter/contextmenu 的节点
   *  也当点击目标，且合成事件无坐标。 */
  tap(id, arg) {
    let ev = {}
    try {
      ev = JSON.parse(String(arg || '{}')) || {}
    } catch (e) {
      /* 无参/畸形参数 = 旧口径，按 click 派发 */
    }
    const type = String(ev.type || 'click')
    const key = 'on' + type.charAt(0).toUpperCase() + type.slice(1)
    const hs = HANDLERS.get(id)
    if (!hs) return 0
    const fn = hs[key]
    if (typeof fn !== 'function') return 0
    try {
      fn({
        type,
        button: 0,
        clientX: Number(ev.x) || 0,
        clientY: Number(ev.y) || 0,
        target: null,
        currentTarget: null,
        preventDefault() {},
        stopPropagation() {},
        stopImmediatePropagation() {},
      })
    } catch (e) {
      lastError = String((e && e.stack) || e)
    }
    return 1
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
