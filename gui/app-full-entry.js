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
// Vue RendererOptions 完整实现（R3-B 专项：全量对齐 11 必需 + 3 可选 nodeOp）
import { createDomOps } from './renderer-ops.js'

// —— 真实整壳（源码零改动）——
import App from 'D:/cache/code_agent/workspace/te/ui/src/App.vue'
import MessageBox from 'D:/cache/code_agent/workspace/te/ui/src/components/MessageBox.vue'
// 真实查找引擎（与宿主 src/find.rs 同语义；探针直接调它，不复制实现）
import { matchLines as matchLinesInText } from 'D:/cache/code_agent/workspace/te/ui/src/find/engine'
// 真实桥发送面（探针验出站命令用）
import { sendSearchFile as sendSearchFileRaw } from 'D:/cache/code_agent/workspace/te/ui/src/bridge/client'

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

/** 探针赋值标量归一（R4）：宿主 call_str 只能传字符串，但 ui.workspaceRoot 之类
 *  的成员需要真正的 null/数字——'null'/'true'/'-1' 按字面量解析，其余原样。
 *  不做 JSON.parse 兜底：路径等含引号的字符串不应被改写。 */
function coerceScalar(v) {
  if (typeof v !== 'string') return v
  if (v === 'null') return null
  if (v === 'undefined') return undefined
  if (v === 'true') return true
  if (v === 'false') return false
  if (/^-?\d+(\.\d+)?$/.test(v)) return Number(v)
  return v
}

/** 元素 DOM 面（R1-C 血训：几何权威在 Rust 控件层——querySelector 恒 null、
 *  几何恒 0，绝不返回假元素，否则 getBoundingClientRect 给 0 几何会产生错误的
 *  scrollTo 调用；真实组件都有 `if (!el) return` 守卫，自然降级为 JS 不滚动） */
// —— DOM 面：交给 renderer-ops.js 的完整 RendererOptions 实现（R3-B 专项）——
//
// 全量对齐 @vue/runtime-core 的 RendererOptions（11 必需 + 3 可选），
// 见 renderer-ops.js 头部说明。此前本文件内联了部分 nodeOps（缺 setScopeId/
// cloneNode/insertStaticContent），是 R3 查找面板首挂即炸的根因。
const domOps = createDomOps({
  SEP_F,
  pushOp: (s) => ops.push(s),
  handlers: HANDLERS,
  fmt,
})

/** 元素 DOM 面（R1-C 血训：几何权威在 Rust 控件层——querySelector 恒 null、
 *  几何恒 0，绝不返回假元素，否则 getBoundingClientRect 给 0 几何会产生错误的
 *  scrollTo 调用；真实组件都有 `if (!el) return` 守卫，自然降级为 JS 不滚动） */
const attachDomFace = domOps.attachDomFace

const nodeOps = domOps.nodeOps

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
        // A.16：标签**身份**探针（title 在 store 里是 undefined，count 也无法区分
        // 「打开的文件标签」与「newTab 造的空标签」——回归断言必须按路径对账）
        case 'paths':
          return JSON.stringify(docs.tabs.map((t) => t.path))
        // A.17 单一 rope 探针：前端**活动标签 model 的全文**（经 monaco-shim →
        // __kb → 宿主 rope）。与宿主 Surface 文本比对即证「是否共用一份 rope」。
        case 'activeText':
          return docs.activeTab && docs.activeTab.model ? String(docs.activeTab.model.getValue()) : ''
        case 'activeUri':
          return docs.activeTab && docs.activeTab.model ? String(docs.activeTab.model.uri || '') : ''
        // A.17：全部标签的 {path, uri, chars}（诊断：证明 file 标签的 model 有真 URI）
        case 'tabUris':
          return JSON.stringify(
            docs.tabs.map((t) => ({
              path: t.path,
              uri: t.model ? String(t.model.uri || '') : null,
              chars: t.model ? String(t.model.getValue()).length : null,
            })),
          )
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
  /** A.17：按路径取标签 model 全文（断言不受「谁是活动标签」影响）。JSON 入参 {path} */
  probeTextOfPath(json) {
    try {
      const o = JSON.parse(String(json || '{}'))
      const docs = useDocuments()
      const want = String(o.path || '')
      const t = docs.tabs.find((x) => String(x.path || '') === want)
      return t && t.model ? String(t.model.getValue()) : ''
    } catch (e) {
      return 'ERR: ' + String((e && e.message) || e)
    }
  },
  /** A.17 反向探针：前端写 model → 宿主 Surface 应立刻可见（同一份 rope）。
   *  参数 JSON：{op:'setValue'|'replace', text, start?, end?, path?}
   *  path 给定则写该路径的标签，否则写活动标签（前者可精确定位到文件标签）。 */
  probeWrite(json) {
    try {
      const o = JSON.parse(String(json || '{}'))
      const docs = useDocuments()
      const tab = o.path ? docs.tabs.find((x) => String(x.path || '') === String(o.path)) : docs.activeTab
      if (!tab || !tab.model) return 'ERR: no model'
      const m = tab.model
      if (o.op === 'replace') {
        m.applyEdits([{ range: { start: o.start, end: o.end }, text: String(o.text == null ? '' : o.text) }])
      } else {
        m.setValue(String(o.text == null ? '' : o.text))
      }
      return 'ok'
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
        ui[name] = coerceScalar(value)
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
        st[method] = coerceScalar(arg)
        return 'ok'
      }
      return 'null'
    } catch (e) {
      return 'ERR: ' + String((e && e.message) || e)
    }
  },
  /** 建测试标签（探针用）。注意 newTab 是 async（await loadMonaco）——
   *  建标签与写文本必须分两拍（R1-B 血训），故返回 'pending' 而非最终态。 */
  seedText() {
    try {
      useDocuments().newTab()
      return 'pending'
    } catch (e) {
      return 'ERR: ' + String((e && e.message) || e)
    }
  },
  /** 写文本到活动标签（seedText 的第二拍） */
  seedApply(text) {
    try {
      const tab = useDocuments().activeTab
      if (!tab) return 'ERR: 无标签'
      tab.model.setValue(text)
      return 'ok'
    } catch (e) {
      return 'ERR: ' + String((e && e.message) || e)
    }
  },
  /** 真实 find 引擎 / 查找桥命令探针（走真实 ui/src/find/engine.ts 与 bridge/client） */
  probeFind(what) {
    try {
      const docs = useDocuments()
      switch (what) {
        case 'matchLines': {
          const tab = docs.activeTab
          if (!tab) return 'ERR: 无活动标签'
          const text = tab.model.getValue()
          if (typeof text !== 'string') return 'ERR: model 文本非字符串'
          // FindCondition 形状 { rule, text, caseSensitive }；matchLines 返回 0-based 下标
          const conditions = [{ rule: 'contains', text: '匹配', caseSensitive: false }]
          return JSON.stringify(matchLinesInText(conditions, text.split('\n')))
        }
        case 'sendSearchFile': {
          sendSearchFileRaw(1, 'C:\\demo\\big.log', 'UTF-8', [
            { connector: null, rule: 'contains', text: 'x', caseSensitive: false },
          ])
          return 'ok'
        }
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