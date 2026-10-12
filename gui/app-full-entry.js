// R1-D：真实 App.vue 作为 app-shell 根组件。
//
// 与 chrome-entry.js 的差异（本轮升级）：
//   chrome-entry = 手写三带拼装（真实 MenuBar/TabBar/StatusBar，但壳层逻辑自建）
//   app-full-entry = **真实 App.vue 整壳**——含 onHostMessage 全量桥接线、两段式
//                    ready、快捷键分发、插件装载、会议 store 接线，全部零改动复用
//
// 只有两个 Monaco 深耦合组件被替换为桩（gui/stubs/，不改 ui/src/**）：
//   EditorHost.vue  → 桩（编辑视口由 Rust EditorSurface 绘制；桩仍 emit ready
//                       以放行 App.vue 的三段门控，否则会话恢复永久排队）
//   PreviewPane.vue → 桩（预览需 DOM v-html；新架构由 Rust 绘制，R4 落地）
//
// ops 协议与其余入口同构（\x1e op / \x1f 字段），vline/tree.rs 零改动消费。

import './host-shims.js'
import './monaco-shim.js'
import { createRenderer, h } from 'vue'
import { createPinia, setActivePinia } from 'pinia'

// —— 真实整壳（源码零改动）——
import App from 'D:/cache/code_agent/workspace/te/ui/src/App.vue'
import MessageBox from 'D:/cache/code_agent/workspace/te/ui/src/components/MessageBox.vue'

import { msgState, confirmBox, settleMsgBox } from 'D:/cache/code_agent/workspace/te/ui/src/msgbox'
import { useDocuments, basename } from 'D:/cache/code_agent/workspace/te/ui/src/stores/documents'
import { useSettings } from 'D:/cache/code_agent/workspace/te/ui/src/stores/settings'
import { useUi } from 'D:/cache/code_agent/workspace/te/ui/src/stores/ui'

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

/** 元素 DOM 面（R1-C 血训：几何权威在 Rust 控件层——querySelector 恒 null、
 *  几何恒 0，绝不返回假元素，否则 getBoundingClientRect 给 0 几何会产生错误的
 *  scrollTo 调用；真实组件都有 `if (!el) return` 守卫，自然降级为 JS 不滚动） */
function attachDomFace(el) {
  el.querySelector = () => null
  el.querySelectorAll = () => []
  el.getBoundingClientRect = () => ({
    left: 0, top: 0, right: 0, bottom: 0, width: 0, height: 0, x: 0, y: 0,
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
  // —— <select> / <input> 面（R2 实证缺口）——
  // Vue 的 v-model 在 <select> 上走 `el.options.length` / `el.selectedIndex` /
  // `el.value`（settings 面板的主题、界面语言、ASR 引擎都是 <option> 选择器）。
  // 缺 options 会抛 "Cannot read properties of undefined (reading 'length')"，
  // 且**只在面板 mounted 时炸**（普通按钮交互不触发）——典型易漏点。
  el.options = el.options || []
  el.selectedIndex = el.selectedIndex ?? -1
  el.value = el.value ?? ''
  el.checked = false
  el.disabled = false
  el.textContent = ''
  el.innerHTML = ''
  el.tagName = String(el.__tag || '').toUpperCase()
  el.tabIndex = 0
  el.dataset = {}
  el.attributes = {}
  el.getAttribute = (k) => el.attributes[k] ?? null
  el.setAttribute = (k, v) => {
    el.attributes[k] = String(v)
  }
  el.removeAttribute = (k) => {
    delete el.attributes[k]
  }
  el.hasAttribute = (k) => k in el.attributes
  el.contains = () => false
  el.closest = () => null
  el.matches = () => false
  el.scrollIntoView = () => {}
  el.setSelectionRange = () => {}
  el.select = () => {}
  return el
}

const nodeOps = {
  createElement(tag) {
    const id = ++nodeId
    const el = attachDomFace({ __id: id, __tag: tag, __children: [], __parent: null })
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
    // <select> 的 options 由 <option> 子节点维护（Vue v-model 读 el.options.length）
    if (parent.__tag === 'select' && child.__tag === 'option') {
      const idx = anchor ? parent.options.indexOf(anchor) : -1
      if (idx >= 0) parent.options.splice(idx, 0, child)
      else parent.options.push(child)
    }
    ops.push(`i${SEP_F}${child.__id}${SEP_F}${parent.__id}${SEP_F}${anchor ? anchor.__id : '-'}`)
  },
  remove(child) {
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
  // DOM 值面同步（R2）：Vue 把 value/selected/checked 走 props 而非 attribute，
  // v-model 的 <select> 读 el.value / el.selectedIndex，<input> 读 el.checked。
  // 不同步会让面板显示的选项与实际状态不一致（静默错值，不报错）。
  if (key === 'value') {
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

/** Transition 空实现（sheet 层不做动画；build 侧 isBuiltInComponent 恒 false
 *  把 <Transition> 编译为 resolveComponent 走此注册表） */
const NoopTransition = {
  props: ['name', 'mode'],
  setup(props, { slots }) {
    return () => (slots.default ? slots.default() : null)
  },
}

let app = null
let mode = ''
let pinia = null
const container = { __id: 1, __tag: 'ROOT', __children: [], __parent: null }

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

const VLINE = {
  /** chrome 形态：挂载真实 App.vue */
  mount(_name, propsJson) {
    mode = 'app-full'
    if (!pinia) {
      pinia = createPinia()
      setActivePinia(pinia)
    }
    app = makeApp(App)
    ops.push(`c${SEP_F}1${SEP_F}ROOT`)
    nodeId = 1
    app.mount(container)
    return ops.join(SEP_OPS)
  },
  setProps(json) {
    // App.vue 不需要宿主 props（状态全走真实 store + 桥协议）
    void json
  },
  act(json) {
    const o = JSON.parse(json)
    if (o.name === 'ui.clickAway') act('ui.clickAway', '')
  },
  ask(json) {
    const o = JSON.parse(json)
    confirmBox(o.message, { title: o.title, danger: o.danger === true }).then((ok) => {
      act('answer', JSON.stringify({ tag: o.tag, ok }))
    })
  },
  esc() {
    settleMsgBox(false)
  },
  drainActs() {
    if (!ACTS.length) return '[]'
    const s = JSON.stringify(ACTS.slice())
    ACTS.length = 0
    return s
  },
  takeOutbound() {
    if (!globalThis.__vlineOut || !globalThis.__vlineOut.length) return '[]'
    const s = JSON.stringify(globalThis.__vlineOut.slice())
    globalThis.__vlineOut.length = 0
    return s
  },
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
  tick() {
    return typeof globalThis.__monacoShimTick === 'function' ? globalThis.__monacoShimTick() : 0
  },
  probeStore(what) {
    try {
      const docs = useDocuments()
      const ui = useUi()
      const settings = useSettings()
      switch (what) {
        case 'tabs':
          return JSON.stringify(docs.tabs.map((t) => ({ id: t.id, title: t.title, dirty: t.dirty })))
        case 'count':
          return String(docs.tabs.length)
        case 'active':
          return JSON.stringify({ index: docs.activeIndex, id: docs.activeTab ? docs.activeTab.id : null })
        case 'theme':
          return String(settings.editor.theme)
        case 'settings':
          return JSON.stringify(settings.editor)
        case 'ui':
          return JSON.stringify({
            workspace: ui.workspaceVisible,
            preview: ui.previewVisible,
            find: ui.findPanelVisible,
          })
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
  /** 直接驱动真实 store 的宿主打开链路（冒烟用：绕过文件对话框） */
  openFromHost(payloadJson) {
    try {
      const msg = JSON.parse(payloadJson)
      void useDocuments().openFromHost(msg)
      return 'ok'
    } catch (e) {
      return 'ERR: ' + String((e && e.message) || e)
    }
  },
  /** 直接驱动真实 ui store（冒烟用：打开设置/查找/预览等面板，不经 DOM 点击）。
   *  参数形态：'methodName' 或 '["methodName", arg]'（后者便于宿主 call_str 透传） */
  probeUi(method, arg) {
    try {
      let name = method
      let value = arg
      // 数组形态：["openSettings"] / ["setX", 1]
      if (typeof method === 'string' && method.trim().startsWith('[')) {
        const arr = JSON.parse(method)
        name = arr[0]
        value = arr.length > 1 ? arr[1] : undefined
      }
      const ui = useUi()
      if (typeof ui[name] === 'function') {
        ui[name](value)
        return 'ok'
      }
      if (name in ui) {
        ui[name] = value === 'true' ? true : value === 'false' ? false : value
        return 'ok'
      }
      return 'ERR: 无此成员 ' + name
    } catch (e) {
      return 'ERR: ' + String((e && e.message) || e)
    }
  },
  /** 直接驱动真实 settings store（冒烟用：改主题/字号/键位） */
  probeSettings(method, arg) {
    try {
      const st = useSettings()
      if (typeof st[method] === 'function') {
        st[method](arg === '' ? undefined : arg)
        return 'ok'
      }
      if (arg !== undefined && method in st) {
        st[method] = arg
        return 'ok'
      }
      return 'null'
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
      msgOpen: msgState.current !== null,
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
        hs[key]({
          target: null,
          currentTarget: null,
          preventDefault() {},
          stopPropagation() {},
          stopImmediatePropagation() {},
        })
        n++
      } catch (e) {
        lastError = String((e && e.stack) || e)
      }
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
    if (app) app.unmount()
    return ops.join(SEP_OPS)
  },
}

globalThis.VLINE = VLINE
