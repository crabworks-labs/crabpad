// R1-C：真实 chrome 入口（替换 App 骨架期的 JS 占位三件套）。
//
// 与 app.js 的分工：
//   app.js = App 骨架期产物（chrome 用 JS 自写占位 + overlay 装载），保留作回归基线
//   chrome.js = 本轮产物——**真实 MenuBar.vue / TabBar.vue / StatusBar.vue**
//
// 架构（MONACO 已按设计丢弃后的正确分工）：
//   · 真实前端组件只负责 chrome 呈现与交互（菜单/标签/状态栏）——它们经真实
//     bridge/client 发命令（chrome.webview shim 承接），经真实 stores 读状态
//   · 文档模型在 Rust 侧（editor-shim 的 __kb 桥把 ITextModel 转发给 rope）
//   · 编辑器视口仍由 Rust 直接绘制（tag editorarea 由控件层留给 Rust 画编辑表面）
//
// ops 协议与 app.js / vline.js 同构（\x1e 分 op / \x1f 分字段），
// 控件层（vline/tree.rs）零改动消费。
//
// 样式纪律（sheet.rs 受控规则）：真实组件的 class 名需在 sheet.rs 有对应规则才
// 出视觉——未登记的 class 静默忽略（本轮 R1-C 先跑通结构，样式补全见 R1-F）。

import '../../../packages/crabpad-sdk/vue-native/runtime/host-shims.js'
import '../components/editor-shim.js'
import { createRenderer, h, reactive, Transition, TransitionGroup } from 'vue'
import { createPinia, setActivePinia } from 'pinia'
import { createShell, createTransport, createTap } from '../../../packages/crabpad-sdk/vue-native/runtime/ops-core.js'

// —— 真实三件套（源码零改动）——
import MenuBar from '../../src/components/MenuBar.vue'
import TabBar from '../../src/components/TabBar.vue'
import StatusBar from '../../src/components/StatusBar.vue'

import { msgState, confirmBox, settleMsgBox } from '../../src/msgbox'
import { useUi } from '../../src/stores/ui'
import { useDocuments } from '../../src/stores/documents'
import { useSettings } from '../../src/stores/settings'

const shell = createShell()
const renderer = createRenderer({ patchProp: shell.patchProp, ...shell.nodeOps })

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
let pinia = null

const transport = createTransport(shell)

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

/** 懒装载 MessageBox（dialog overlay 用；避免 chrome 形态白挂一个常量组件） */
let MessageBoxMount = null
import MessageBox from '../../src/components/MessageBox.vue'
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
    app.mount(shell.makeRoot('ROOT')) // ROOT 恒占 id=1（ops-core 内已归零计数器）
    return shell.join()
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
      shell.act('answer', JSON.stringify({ tag: o.tag, ok }))
    })
  },
  esc() {
    settleMsgBox(false)
  },
  // JS → 宿主动作队列 + 桥出站/入站通道（drainActs / takeOutbound / pushHost）
  ...transport,
  /** 驱动到期定时器（documents 嗅探防抖等；宿主每帧调） */
  tick() {
    return typeof globalThis.__editorShimTick === 'function' ? globalThis.__editorShimTick() : 0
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
      acts: shell.ACTS.length,
      outbound: (globalThis.__vlineOut || []).length,
      listeners: (globalThis.__vlineInHandlers || []).length,
      error: shell.errs.error,
      warn: shell.errs.warn,
    })
  },
  // 热修 §13 定稿语义（按类型派发 + 带坐标 + target=命中元素），见 ops-core.js
  imageState: shell.imageState,
  transitionEvent: shell.transitionEvent,
  animationEvent: shell.animationEvent,
  pumpTimers() { return VLINE.tick() },
  timerWaitMs() { return String(globalThis.__vlineTimerWaitMs?.() ?? -1) },
  setRects(json) {
    shell.setRects(JSON.parse(json))
    return shell.join()
  },
  tap: createTap(shell, { physicalOutside: true }),
  outsidePointer: createTap(shell),
  take: () => shell.take(),
  unmount() {
    app.unmount()
    return shell.join()
  },
}

globalThis.VLINE = VLINE

/** 编辑命令桥（与根 crabpad.js 同款）：MenuBar 的大小写转换项经 shim getAction
 *  转发到 chrome 私有 act 通道，由宿主 AppShell::run_editor_action 执行。 */
globalThis.__crabpadEditorAction = function (id) {
  shell.act('editor.action', String(id))
}
