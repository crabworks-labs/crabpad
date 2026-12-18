// R1-D：真实 App.vue 作为 app-shell 根组件。
//
// 与 ui/native/entries/chrome.js 的差异（本轮升级）：
//   chrome.js = 手写三带拼装（真实 MenuBar/TabBar/StatusBar，但壳层逻辑自建）
//   crabpad.js = **真实 App.vue 整壳**——含 onHostMessage 全量桥接线、两段式
//                    ready、快捷键分发、插件装载、会议 store 接线，全部零改动复用
//
// EditorHost / PreviewPane **不是桩**：真实组件照常打包（ui/src/components/*.vue），
// 它们依赖的编辑器/DOM 面由本入口第 16 行的 `editor-shim.js` + host-shims.js 承接。
// 曾计划的桩替换（根目录 stubs/）经取证从未生效——打包插件的 onResolve filter 从不
// 命中 `./components/EditorHost.vue`，桩源码已随该死代码一并删除（见 build-ui.cjs 注）。
// 编辑视口与预览的像素归 Rust 侧绘制；两者能力边界以 shim 实际覆盖度为准，勿按「有桩」判断。
//
// ops 协议与其余入口同构（\x1e op / \x1f 字段），vline/tree.rs 零改动消费。

import './packages/crabpad-sdk/vue-native/runtime/host-shims.js'
import './ui/native/components/editor-shim.js'
import { createRenderer, h, Transition, TransitionGroup, watch } from 'vue'
import { createPinia, setActivePinia } from 'pinia'
// 机制壳（假 DOM + prop 通道 + 事件派发）：第十五批 B 起五个入口共用一份
import { SEP_F, createShell, createTransport, createTap } from './packages/crabpad-sdk/vue-native/runtime/ops-core.js'
// 两条事件注册通道（v-model 的 addEventListener 与模板 `@event` 的 handlers 表，
// 后者还可能是 Vue fallthrough 合并出的**数组**）一起叫醒——见 dispatchDomEvent 注释
import { dispatchDomEvent } from './packages/crabpad-sdk/vue-native/runtime/renderer-ops.js'
import { createWindowApi } from './packages/crabpad-sdk/vue-native/runtime/window-api.js'
import { createHostApi } from './packages/crabpad-sdk/vue-native/runtime/host-api.js'

// —— 真实整壳（源码零改动）——
import App from './ui/src/App.vue'
import MessageBox from './ui/src/components/MessageBox.vue'
// 真实查找引擎（与宿主 src/find.rs 同语义；探针直接调它，不复制实现）
import { matchLines as matchLinesInText } from './ui/src/find/engine'
// 真实桥发送面（探针验出站命令用）
import { sendSearchFile as sendSearchFileRaw } from './ui/src/bridge/client'

import { msgState, confirmBox, settleMsgBox } from './ui/src/msgbox'
import { useDocuments, basename } from './ui/src/stores/documents'
import { useSettings } from './ui/src/stores/settings'
import { useUi } from './ui/src/stores/ui'
import { useMeeting } from './ui/src/meeting/store'

// 机制壳（nodeOps / patchProp / tap / transport）全在 ops-core.js → renderer-ops.js：
// 全量对齐 @vue/runtime-core 的 RendererOptions（11 必需 + 3 可选）。此前本文件与
// 其余四份入口各内联一套 nodeOps（缺 setScopeId/cloneNode/insertStaticContent 的那
// 几份是 R3 查找面板首挂即炸的根因），现在只剩一处。
// byId / HANDLERS 是假 DOM 的元素面与事件登记表——下面的 select/input/key 探针直读它们。
const shell = createShell()
const { ops, ACTS, act, byId, HANDLERS } = shell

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

// —— M3.2：<select> 状态同步 ——
//
// 控件层（Rust）把 select 当**单行文本控件**画：只显示选中项标签，option
// 子节点不进布局（原来所有选项文字被拼成一行，就是「Cascadia MonoConsolas…」）。
// JS 侧负责在每次 take 前把「选中标签/下标/最长选项」作为私有 prop 推给宿主。
//
// 选中态判定优先 selectedIndex：Vue 单选的 setSelected 只改 selectedIndex，
// 不会回写 option.selected（浏览器里由 DOM 自动联动，假 DOM 必须自己兜）。
const sanField = (s) => String(s == null ? '' : s).replace(/[\x1e\x1f]/g, ' ')

function textOfNode(n) {
  if (!n) return ''
  if (n.__text != null) return String(n.__text)
  if (typeof n.textContent === 'string' && n.textContent) return n.textContent
  let s = ''
  for (const c of n.__children || []) s += textOfNode(c)
  return s
}

function optionValueOf(o) {
  return o && '_value' in o ? o._value : o ? o.value : ''
}

function selectedIndexOf(el) {
  const opts = el.options || []
  let i = typeof el.selectedIndex === 'number' ? el.selectedIndex : -1
  if (!(i >= 0 && i < opts.length)) i = opts.findIndex((o) => o.selected)
  if (!(i >= 0 && i < opts.length) && el.value !== '') {
    const want = String(el.value)
    i = opts.findIndex((o) => String(optionValueOf(o)) === want)
  }
  return i
}

function selectStateOf(el) {
  const opts = el.options || []
  const idx = selectedIndexOf(el)
  return {
    id: el.__id,
    selected: idx,
    label: idx >= 0 && idx < opts.length ? sanField(textOfNode(opts[idx])) : '',
    value: idx >= 0 && idx < opts.length ? sanField(optionValueOf(opts[idx])) : '',
    multiple: !!el.multiple,
    options: opts.map((o, i) => ({
      label: sanField(textOfNode(o)),
      value: sanField(optionValueOf(o)),
      selected: i === idx,
      disabled: !!o.disabled,
    })),
  }
}

/** M3.3：text input 值面同步——Vue 的 vModelText 在 beforeUpdate 里直接写
 *  `el.value`（不走 patchProp），只靠 props 通道会漏掉程序性赋值（清空/回填）。
 *  take() 前统一扫一遍，值变才推私有 prop，绘制读 `__inputValue`。 */
function syncInputs() {
  for (const el of byId.values()) {
    if (el.__tag !== 'input' && el.__tag !== 'textarea') continue
    const v = sanField(el.value == null ? '' : String(el.value))
    if (el.__syncValue !== v) {
      el.__syncValue = v
      ops.push(`p${SEP_F}${el.__id}${SEP_F}__inputValue${SEP_F}${v}`)
    }
  }
}

function syncSelects() {
  for (const el of byId.values()) {
    if (el.__tag !== 'select') continue
    const opts = el.options || []
    const idx = selectedIndexOf(el)
    const label = idx >= 0 && idx < opts.length ? sanField(textOfNode(opts[idx])) : ''
    let widest = ''
    for (const o of opts) {
      const t = sanField(textOfNode(o))
      if (t.length > widest.length) widest = t
    }
    if (el.__syncLabel !== label) {
      el.__syncLabel = label
      ops.push(`p${SEP_F}${el.__id}${SEP_F}__selectedLabel${SEP_F}${label}`)
    }
    if (el.__syncIndex !== idx) {
      el.__syncIndex = idx
      ops.push(`p${SEP_F}${el.__id}${SEP_F}__selectedIndex${SEP_F}${idx}`)
    }
    if (el.__syncWidest !== widest) {
      el.__syncWidest = widest
      ops.push(`p${SEP_F}${el.__id}${SEP_F}__selectMaxLabel${SEP_F}${widest}`)
    }
  }
}

const renderer = createRenderer({ patchProp: shell.patchProp, ...shell.nodeOps })

let app = null
let mode = ''
let pinia = null
let stopModelWatch = null
let rootNode = null
let windowQueued = []
let hostQueued = []

const flushSdkQueues = () => {
  if (!rootNode) return
  if (windowQueued.length) {
    const batch = windowQueued.splice(0, windowQueued.length)
    ops.push(`p${SEP_F}${rootNode.__id}${SEP_F}__windowCommands${SEP_F}${JSON.stringify(batch)}`)
  }
  if (hostQueued.length) {
    const batch = hostQueued.splice(0, hostQueued.length)
    ops.push(`p${SEP_F}${rootNode.__id}${SEP_F}__hostRequests${SEP_F}${JSON.stringify(batch)}`)
  }
}

const windowCtrl = createWindowApi({
  enqueue(command) { windowQueued.push(command) },
  onError: shell.onError,
})

const hostApi = createHostApi({
  enqueue(request) { hostQueued.push(request) },
  onError: shell.onError,
})

globalThis.crabpad = Object.freeze({
  ...(globalThis.crabpad && typeof globalThis.crabpad === 'object' ? globalThis.crabpad : {}),
  invoke: hostApi.invoke,
  window: windowCtrl.api,
  windows: hostApi.windows,
  events: hostApi.events,
  clipboard: hostApi.clipboard,
  store: hostApi.store,
  dialog: hostApi.dialog,
  shell: hostApi.shell,
  app: hostApi.app,
})

function makeApp(root) {
  const a = renderer.createApp(root)
  a.component('Transition', Transition)
  a.component('TransitionGroup', TransitionGroup)
  a.config.errorHandler = shell.onError
  a.config.warnHandler = shell.onWarn
  if (!pinia) {
    pinia = createPinia()
    setActivePinia(pinia)
  }
  a.use(pinia)
  return a
}

const transport = createTransport(shell)

const VLINE = {
  /** chrome 形态：挂载真实 App.vue */
  mount(_name, propsJson) {
    mode = 'app-full'
    if (!pinia) {
      pinia = createPinia()
      setActivePinia(pinia)
    }
    app = makeApp(App)
    const docs = useDocuments()
    stopModelWatch = watch(() => docs.activeTab?.model, model => {
      if (model) act('tab.switch', JSON.stringify({ handle: model.__kbHandle }))
    }, { immediate: true })
    // makeRoot 内聚「ROOT 恒占 id=1」血训：计数器归零后建根，Vue 的
    // createElement 从 2 起，不会复用 id=1 把根覆盖掉
    rootNode = shell.makeRoot('ROOT')
    app.mount(rootNode)
    flushSdkQueues()
    return shell.join()
  },
  setProps(json) {
    const edit = JSON.parse(json).nativeEdit
    if (edit) globalThis.__crabpadNativeEdit(edit.handle, edit.revision)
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
  /** 宿主↔JS 通道：drainActs / takeOutbound / pushHost —— 见 ops-core.js */
  ...transport,
  tick() {
    return typeof globalThis.__editorShimTick === 'function' ? globalThis.__editorShimTick() : 0
  },
  /** 宿主每帧泵：执行到期的**一次性**定时器（组件内延时——naive 子菜单的
   *  `useDeferredTrue`、菜单宽限期收起、过渡收束）。与 `tick()` 同一实现，单列
   *  命名是给宿主的探测面：`has_fn('pumpTimers')` 为假 ⇒ 该 entry 没装定时通道，
   *  宿主逐帧泵与「到点唤醒」整段跳过，行为与旧 entry 逐字节一致。 */
  pumpTimers() {
    return VLINE.tick()
  },
  /** 距下一个待执行定时器还有多少**真实**毫秒；-1 = 无待办。宿主只在 ≥0 时建
   *  唤醒等待，零待办零帧（与光标闪烁同一条空转闸）。一律回**串**：宿主的
   *  `call_str_ret` 按 String 取出参，回数字会类型不符拿到空串。 */
  timerWaitMs() {
    return String(
      typeof globalThis.__vlineTimerWaitMs === 'function'
        ? globalThis.__vlineTimerWaitMs()
        : -1,
    )
  },
  /** 截图档：虚拟时钟前跳 + 排空到期链（不走墙钟，帧序确定可复现）。 */
  advanceTimers(ms) {
    return String(
      typeof globalThis.__vlineAdvanceTimers === 'function'
        ? globalThis.__vlineAdvanceTimers(ms)
        : -1,
    )
  },
  /** 闸门/单测探针：排一个 `ms` 毫秒后自增计数的一次性定时器——证明通道真的会跑，
   *  而不是只把回调存进表里。配对读回见 `probeTimerCount`。 */
  armProbeTimer(ms) {
    globalThis.__vlineProbeTimer = 0
    globalThis.setTimeout(() => {
      globalThis.__vlineProbeTimer = (globalThis.__vlineProbeTimer || 0) + 1
    }, Number(ms) || 0)
    return 'ok'
  },
  probeTimerCount() {
    return String(globalThis.__vlineProbeTimer || 0)
  },
  /** 浮层收敛（vueuc Follower / Teleport）：Rust 把本帧 layout 的 rect 表回传
   *  `{w,h,rects:{id:[x,y,w,h]}}`（**逻辑 CSS px**，与 `transform: translate(…px)`
   *  同口径——宿主下一轮 resolve 还会按 DPI 放大），整帧落定后分别通知位置变化、
   *  真实 viewport resize 和内容尺寸 ResizeObserver；稳定帧不制造回调。
   *  返回 void：Rust 以之后 sync 取到的 ops 数判收敛（0 = 浮层已落位）。 */
  setRects(json) {
    let data = {}
    try {
      data = JSON.parse(String(json || '{}')) || {}
    } catch (e) {
      shell.errs.error = String(e)
    }
    shell.setRects(data)
  },
  probeStore(what) {
    try {
      const docs = useDocuments()
      const ui = useUi()
      const settings = useSettings()
      // setTheme（2026-10-31 菜单批）：宿主约定单字符串参数，带参走 JSON——
      // probeStore('{"op":"setTheme","theme":"dark"}')。截图档的主题帧经宿主
      // settings_put 直写落盘/应用链，但前端 store 不感知 ⇒ naiveTheme 的
      // watchEffect 永远等不到播种（真实对话框保存会经 store.$patch 走到这）。
      // 本探针补齐 store 侧链路，与真实路径同语义。
      if (what && what.startsWith('{"op":"setTheme"')) {
        const o = JSON.parse(what)
        settings.setTheme(String(o.theme || 'light'))
        return String(settings.editor.theme)
      }
      switch (what) {
        case 'tabs':
          return JSON.stringify(docs.tabs.map((t) => ({ id: t.id, title: t.title, dirty: t.dirty })))
        case 'count':
          return String(docs.tabs.length)
        // A.16：标签**身份**探针（title 在 store 里是 undefined，count 也无法区分
        // 「打开的文件标签」与「newTab 造的空标签」——回归断言必须按路径对账）
        case 'paths':
          return JSON.stringify(docs.tabs.map((t) => t.path))
        // A.17 单一 rope 探针：前端**活动标签 model 的全文**（经 editor-shim →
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
        // 第十五批 D（原 check-stores.cjs 迁宿主）：关脏标签必须走真实确认框结算，
        // 行语义与内核账目都要能从 Rust 侧读到——这三条是 store 驱动链的收口判据。
        case 'closeActive':
          docs.closeTab(docs.activeIndex)
          return 'ok'
        case 'msgState':
          return JSON.stringify(
            msgState.current
              ? { isConfirm: msgState.current.isConfirm === true, danger: msgState.current.danger === true }
              : null,
          )
        case 'settleMsgYes':
          settleMsgBox(true)
          return 'ok'
        case 'hasModel':
          return String(!!(docs.activeTab && docs.activeTab.model))
        case 'modelLines':
          return String(docs.activeTab && docs.activeTab.model ? docs.activeTab.model.getLineCount() : -1)
        case 'kernelStats':
          return String(globalThis.__kb ? globalThis.__kb.kernelStats() : 'none')
        default:
          if (what.startsWith('modelLine:')) {
            const m = docs.activeTab && docs.activeTab.model
            const line = Number(what.slice('modelLine:'.length)) || 1
            return m ? String(m.getLineContent(line)) : 'ERR: no model'
          }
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
  /** 会议域探针（截图档驱动真实 store 的会议首页/新建弹窗；宿主键入回读也用
   *  `state`）。不带参数以外的副作用：create/open 都走用户真实入口（ui.openMeetingMode
   * / meeting.openCreateDialog），不伪造弹窗状态。 */
  probeMeeting(what) {
    try {
      const meeting = useMeeting()
      const ui = useUi()
      switch (what) {
        case 'open':
          ui.openMeetingMode()
          // 首页惰性视图：openMode 只拉数据，不强制切视图（会重进上次的工作台）
          meeting.view = 'list'
          return 'ok'
        case 'create':
          meeting.openCreateDialog()
          return String(meeting.createDialogOpen)
        case 'closeCreate':
          meeting.closeCreateDialog()
          return String(meeting.createDialogOpen)
        // 工作台空壳（不建会话、不写盘）：只切视图验两栏布局几何
        case 'workbench':
          meeting.closeCreateDialog()
          meeting.view = 'workbench'
          return 'ok'
        // 回编辑区（会议视图退出，映在下一帧）
        case 'list':
          meeting.view = 'list'
          return 'ok'
        case 'state':
          return JSON.stringify({
            view: meeting.view,
            create: meeting.createDialogOpen,
            title: meeting.title,
            project: meeting.project,
            participants: meeting.participants.map((p) => p.name),
          })
        default:
          return 'null'
      }
    } catch (e) {
      return 'ERR: ' + String((e && e.message) || e)
    }
  },
  /** 菜单编辑动作（大小写/注释/移动行）真实链路：documents.runEditorAction
   *  → shim getAction().run() → `editor.action` act → 宿主 run_editor_action。 */
  probeEditorAction(actionId) {
    try {
      useDocuments().runEditorAction(String(actionId))
      return 'ok'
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
  /** 建测试标签（探针用）。注意 newTab 是 async（await loadEditorApi）——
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
  /** M3.2：select 状态（宿主开原生下拉前取选项表）。JSON 入参 {id} */
  selectInfo(json) {
    try {
      const o = JSON.parse(String(json || '{}'))
      const el = byId.get(Number(o.id))
      if (!el || el.__tag !== 'select') return 'ERR: 非 select 节点'
      return JSON.stringify(selectStateOf(el))
    } catch (e) {
      return 'ERR: ' + String((e && e.message) || e)
    }
  },
  /** M3.2：选中项落位 + 合成 change（叫醒 vModelSelect 的 addEventListener） */
  selectPick(json) {
    try {
      const o = JSON.parse(String(json || '{}'))
      const el = byId.get(Number(o.id))
      if (!el || el.__tag !== 'select') return 'ERR: 非 select 节点'
      const opts = el.options || []
      const idx = Number(o.index)
      if (!Number.isInteger(idx) || idx < 0 || idx >= opts.length) return 'ERR: 下标越界'
      if (opts[idx].disabled) return 'ERR: 选项已禁用'
      for (let i = 0; i < opts.length; i++) opts[i].selected = i === idx
      el.selectedIndex = idx
      const v = optionValueOf(opts[idx])
      el.value = v == null ? '' : String(v)
      el.valueAsNumber = Number(el.value)
      el.dispatchEvent({ type: 'input', bubbles: true, cancelable: false })
      el.dispatchEvent({ type: 'change', bubbles: true, cancelable: false })
      return 'ok'
    } catch (e) {
      return 'ERR: ' + String((e && e.message) || e)
    }
  },
  /** M3.3：宿主编辑后的值回写。设 el.value + 合成 input（vModelText 的
   *  addEventListener('input') 由此叫醒），不做 change（浏览器里 change 只在
   *  失焦/回车触发；每键都发会误触 @change 提交语义）。 */
  inputSet(json) {
    try {
      const o = JSON.parse(String(json || '{}'))
      const el = byId.get(Number(o.id))
      if (!el || (el.__tag !== 'input' && el.__tag !== 'textarea')) return 'ERR: 非 input 节点'
      // range 走 value 通道（无 text 字段）；文本输入仍只认 text，避免误写空串
      const raw = o.text == null ? (o.value == null ? '' : o.value) : o.text
      const v = String(raw)
      el.value = v
      el._value = v
      el.valueAsNumber = Number(v)
      el.dispatchEvent({ type: 'input', bubbles: true, cancelable: false })
      return 'ok'
    } catch (e) {
      return 'ERR: ' + String((e && e.message) || e)
    }
  },
  /** M3.3：keydown 经统一捕获/冒泡路径派发，输入框的 Enter 能到面板根。
   *  返回 '1' = preventDefault。 */
  key(json) {
    try {
      const o = JSON.parse(String(json || '{}'))
      const cur = byId.get(Number(o.id)) || null
      if (!cur) return '0'
      const ev = {
        type: 'keydown',
        bubbles: true,
        cancelable: true,
        key: String(o.key || ''),
        code: String(o.code || ''),
        ctrlKey: !!o.ctrl,
        shiftKey: !!o.shift,
        altKey: !!o.alt,
        metaKey: !!o.meta,
        isComposing: !!o.composing,
      }
      dispatchDomEvent(cur, ev, HANDLERS, errors => {
        shell.errs.error = errors.join(' ;; ') + ' | in-keydown key=' + String(o.key)
      })
      return ev.defaultPrevented ? '1' : '0'
    } catch (e) {
      return 'ERR: ' + String((e && e.message) || e)
    }
  },
  /** 诊断/探针：全部 input/textarea 的值面快照 */
  inputs() {
    const out = []
    for (const el of byId.values()) {
      if (el.__tag !== 'input' && el.__tag !== 'textarea') continue
      out.push({
        id: el.__id,
        tag: el.__tag,
        className: String(el.__className || ''),
        value: String(el.value == null ? '' : el.value),
        placeholder: String(el.placeholder == null ? '' : el.placeholder),
        disabled: !!el.disabled,
      })
    }
    return JSON.stringify(out)
  },
  /** 诊断/探针：全部 select 的状态快照 */
  selects() {
    const out = []
    for (const el of byId.values()) {
      if (el.__tag === 'select') out.push(selectStateOf(el))
    }
    return JSON.stringify(out)
  },
  diag() {
    return JSON.stringify({
      mode,
      acts: ACTS.length,
      outbound: (globalThis.__vlineOut || []).length,
      listeners: (globalThis.__vlineInHandlers || []).length,
      msgOpen: msgState.current !== null,
      error: shell.errs.error,
      warn: shell.errs.warn,
    })
  },
  // 热修 §13 定稿语义（按类型派发 + 带坐标 + target=命中元素），见 ops-core.js
  imageState: shell.imageState,
  transitionEvent: shell.transitionEvent,
  animationEvent: shell.animationEvent,
  tap: createTap(shell, { physicalOutside: true }),
  outsidePointer: createTap(shell),
  take() {
    return shell.take(() => {
      flushSdkQueues()
      syncInputs()
      syncSelects()
    })
  },
  windowState(json) {
    windowCtrl.applyState(JSON.parse(json || '{}'))
    return shell.join()
  },
  windowEvent(json) {
    return windowCtrl.handleWindowEvent(JSON.parse(json || '{}'))
  },
  hostResult(json) {
    hostApi.handleResponses(JSON.parse(json || '[]'))
    return shell.join()
  },
  hostEvent(json) {
    hostApi.handleEvent(JSON.parse(json || '{}'))
    return shell.join()
  },
  unmount() {
    stopModelWatch?.()
    stopModelWatch = null
    windowQueued = []
    hostQueued = []
    windowCtrl.dispose()
    hostApi.dispose()
    rootNode = null
    if (app) app.unmount()
    return shell.join()
  },
}

globalThis.VLINE = VLINE

/** 编辑命令桥（菜单「转为大写 / 转为小写 / 首字母大写」）：shim 的
 *  editor.getAction(id).run() 把动作 id 交回这里 → chrome 私有 act 通道 →
 *  宿主 AppShell::run_editor_action（内核实现在 Rust，选区面也在宿主）。 */
globalThis.__crabpadEditorAction = function (id) {
  act('editor.action', String(id))
}
