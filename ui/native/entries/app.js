// V 线 App 骨架入口（E5「App 骨架批次」）：chrome（菜单/标签/状态栏）× Vue3
// createRenderer → 结构化 ops；真实组件复用 MessageBox / AboutDialog / FileIcon
//（源码零改动，与 ui-entry 同一编译链）。
//
// 与 ui-entry 的分工：ui-entry = 单组件适配工装（每场景独立 runtime）；
// app-entry = 常驻 chrome 树 + overlay 层装载（弹窗/菜单下拉每层独立 VlineApp，
// 沿用「每场景独立 QuickJS runtime」的既定隔离模式——单 renderer 双 app 树
// 会产生第二个不可达根，不可行）。
//
// ops 协议与 vline.js / ui.js 完全同构（\x1e 分隔 op / \x1f 分隔字段）；
// 三者连同 chrome.js / 根 crabpad.js 现在共用同一套机制壳（ops-core.js），
// 本文件只留「自己的根组件 + 自己的探针」。
//
// App 契约（与 Rust 侧 appshell.rs 镜像）：
//   VLINE.mount(propsJson)           常驻 chrome 装载（tabs/active/status/scale）
//   VLINE.mountOverlay(name, json)   overlay 装载（menu|dialog；独立 VlineApp）
//   VLINE.setProps(json)             宿主推送 app 状态（响应式重渲染）
//   VLINE.act(json)                  宿主 → JS 动作（ui.clickAway 收菜单等）
//   VLINE.ask(json)                  宿主请求确认弹窗（overlay-dialog 形态）
//   VLINE.drainActs() → JSON         JS → 宿主事件队列（{name,arg} 数组）
//   VLINE.diag() → JSON              冒烟对账（error/warn/弹窗态/acts 长度）
//
// chrome 树 tag 契约：menubar / tabbar / statusbar / editorarea —— Rust 侧经
// tree.find_by_tag + layout rects 取三带几何推导编辑器视口（单一几何权威）。
// 样式纪律：边框/圆角等走 sheet.rs 受控类（app-menubar 等），行内 style 只用
// style.rs 支持的布局/颜色/字号键——未支持键会被静默忽略（血训：不要依赖）。

import { installPreviewTimers } from '../../../packages/crabpad-sdk/vue-native/runtime/host-shims.js'
import { createRenderer, h, reactive, Transition, TransitionGroup } from 'vue'
import { createPinia } from 'pinia'
import MessageBox from '../../src/components/MessageBox.vue'
import AboutDialog from '../../src/components/AboutDialog.vue'
import FileIcon from '../../src/components/FileIcon.vue'
import { msgState, confirmBox, settleMsgBox } from '../../src/msgbox'
import { memState } from '../../src/aboutMem'
import { useUi } from '../../src/stores/ui'
import { createShell, createTransport, createTap } from '../../../packages/crabpad-sdk/vue-native/runtime/ops-core.js'

const shell = createShell()
const timers = installPreviewTimers(shell.onError)
const { ACTS, act } = shell

const renderer = createRenderer({ patchProp: shell.patchProp, ...shell.nodeOps })

// —— app 状态（宿主权威，setProps 推送；菜单开合 = 纯 UI 态归 JS）——
const appState = reactive({
  tabs: [], // {id, title, ext, dirty}
  activeId: 0,
  status: { path: '', lines: 0, ln: 1, col: 1, enc: 'UTF-8', lang: '' },
  scale: 1,
  // 菜单定义（静态；item.action = 发给宿主的 act 名）
  menus: [
    {
      title: '文件',
      items: [
        { label: '新建', action: 'file.new', shortcut: 'Ctrl+N' },
        { label: '打开…', action: 'file.open', shortcut: 'Ctrl+O' },
        { sep: true },
        { label: '保存', action: 'file.save', shortcut: 'Ctrl+S' },
        { label: '另存为…', action: 'file.saveAs', shortcut: 'Ctrl+Shift+S' },
        { sep: true },
        { label: '退出', action: 'app.exit', shortcut: 'Alt+F4' },
      ],
    },
    {
      title: '编辑',
      items: [
        { label: '撤销', action: 'edit.undo', shortcut: 'Ctrl+Z' },
        { label: '重做', action: 'edit.redo', shortcut: 'Ctrl+Y' },
        { sep: true },
        { label: '剪切', action: 'edit.cut', shortcut: 'Ctrl+X' },
        { label: '复制', action: 'edit.copy', shortcut: 'Ctrl+C' },
        { label: '粘贴', action: 'edit.paste', shortcut: 'Ctrl+V' },
      ],
    },
    {
      title: '帮助',
      items: [{ label: '关于 CrabPad', action: 'help.about', shortcut: '' }],
    },
  ],
  openMenu: -1, // 展开的菜单下标（-1 = 全收起）
})

/** px 随 scale（物理像素口径与 Rust 同源：props.scale） */
const px = (n) => Math.round(n * appState.scale)

// —— chrome 组件（vline 原生新写；Menu/Tab/Status 的零改动适配属
//   「桥通道 QuickJS 化」阶段，依赖 documents/ui 全量 store 形状）——

const AppMenuBar = {
  setup() {
    const toggle = (i) => {
      const opening = appState.openMenu !== i
      appState.openMenu = opening ? i : -1
      // 弹出层由宿主装载（独立 VlineApp）——JS 只回流开合意图
      act(opening ? 'menu.open' : 'menu.close', JSON.stringify({ index: i }))
    }
    return { appState, px, toggle }
  },
  render() {
    const { appState, px, toggle } = this
    return h(
      'menubar',
      {
        class: 'app-menubar',
        style: { width: '100%', height: px(28) + 'px', flexShrink: 0 },
      },
      appState.menus.map((m, i) =>
        h(
          'panel',
          {
            class: 'app-menu-title' + (appState.openMenu === i ? ' active' : ''),
            style: {
              padding: '0 ' + px(12) + 'px',
              alignItems: 'center',
              justifyContent: 'center',
              color: '#e8e8ea',
              fontSize: px(12.5) + 'px',
            },
            onClick: () => toggle(i),
          },
          [h('label', { style: { color: '#e8e8ea', fontSize: px(12.5) + 'px' } }, m.title)]
        )
      )
    )
  },
}

const AppTabBar = {
  setup() {
    return { appState, px, act }
  },
  render() {
    const { appState, px, act } = this
    const kids = appState.tabs.map((tab) => {
      const isActive = tab.id === appState.activeId
      return h(
        'panel',
        {
          class: 'app-tab' + (isActive ? ' active' : '') + (tab.dirty ? ' dirty' : ''),
          style: {
            flexDirection: 'row',
            alignItems: 'center',
            gap: px(6) + 'px',
            padding: '0 ' + px(10) + 'px',
            height: px(33) + 'px',
            flexShrink: 0,
          },
          onClick: () => act('tab.switch', JSON.stringify({ id: tab.id })),
        },
        [
          tab.dirty
            ? h('label', { style: { color: '#e88072', fontSize: px(13) + 'px' } }, '●')
            : h(FileIcon, { name: tab.title, size: px(14) }),
          h(
            'label',
            {
              class: 'app-tab-label',
              style: { fontSize: px(12) + 'px' },
            },
            tab.title
          ),
          h(
            'panel',
            {
              class: 'app-tab-close',
              style: {
                width: px(16) + 'px',
                height: px(16) + 'px',
                alignItems: 'center',
                justifyContent: 'center',
                fontSize: px(12) + 'px',
              },
              onClick: () => act('tab.close', JSON.stringify({ id: tab.id })),
            },
            '×'
          ),
        ]
      )
    })
    return h(
      'tabbar',
      {
        class: 'app-tabbar',
        style: {
          width: '100%',
          height: px(35) + 'px',
          flexDirection: 'row',
          alignItems: 'flex-end',
          gap: px(2) + 'px',
          padding: '0 ' + px(6) + 'px',
          flexShrink: 0,
        },
      },
      kids
    )
  },
}

const AppStatusBar = {
  setup() {
    return { appState, px }
  },
  render() {
    const { appState, px } = this
    const st = appState.status
    const seg = (text, extra) =>
      h('label', { class: 'app-status-seg', style: { fontSize: px(11.5) + 'px', ...(extra || {}) } }, text)
    return h(
      'statusbar',
      {
        class: 'app-statusbar',
        style: {
          width: '100%',
          height: px(24) + 'px',
          flexDirection: 'row',
          alignItems: 'center',
          gap: px(16) + 'px',
          padding: '0 ' + px(10) + 'px',
          flexShrink: 0,
        },
      },
      [
        seg(st.path ? st.path : '未命名'),
        seg('行 ' + st.ln + '，列 ' + st.col),
        seg(st.lines + ' 行'),
        seg(st.enc),
        seg(st.lang),
      ]
    )
  },
}

/** AppRoot：chrome 三带 + 编辑器占位（tag editorarea——Rust 在该区域画编辑表面） */
const AppRoot = {
  setup() {
    return { appState, px }
  },
  render() {
    return h(
      'panel',
      {
        class: 'app-root',
        style: { width: '100%', height: '100%', flexDirection: 'column' },
      },
      [h(AppMenuBar), h(AppTabBar), h('editorarea', {
        class: 'app-editor-area',
        style: { width: '100%', flexGrow: 1 },
      }), h(AppStatusBar)]
    )
  },
}

// —— overlay 层组件（每层独立 VlineApp 装载）——

/** 菜单下拉（props: {menu, x, y, scale}）：全屏接层（点外收起）+ 弹出面板 */
const AppMenu = {
  setup() {
    return { props: overlayProps, px: (n) => Math.round(n * (overlayProps.scale || 1)) }
  },
  render() {
    const { props, px } = this
    const items = props.menu ? props.menu.items : []
    const pick = (item) => {
      if (item.sep) return
      act('menu.item', JSON.stringify({ action: item.action }))
    }
    return h(
      'panel',
      {
        class: 'menu-overlay',
        style: {
          width: '100%',
          height: '100%',
          flexDirection: 'column',
          alignItems: 'flex-start',
          // x/y 由宿主按 chrome 布局 rect 计算后传入——已是物理像素，
          // 不再乘 scale（双重缩放血训：锚点漂到 2 倍位置）
          padding: (props.y || 0) + 'px 0 0 ' + (props.x || 0) + 'px',
        },
        onClick: () => act('menu.dismiss', ''),
      },
      [
        h(
          'panel',
          {
            class: 'menu-popup',
            style: {
              minWidth: px(180) + 'px',
              flexDirection: 'column',
              padding: px(4) + 'px',
            },
          },
          items.map((item) =>
            item.sep
              ? h('panel', {
                  class: 'menu-sep',
                  style: { width: '100%', height: '1px', margin: px(4) + 'px ' + px(8) + 'px' },
                })
              : h(
                  'panel',
                  {
                    class: 'menu-item',
                    style: {
                      width: '100%',
                      flexDirection: 'row',
                      alignItems: 'center',
                      justifyContent: 'space-between',
                      gap: px(24) + 'px',
                      padding: px(6) + 'px ' + px(12) + 'px',
                    },
                    onClick: () => pick(item),
                  },
                  [
                    h('label', { style: { color: '#e8e8ea', fontSize: px(12.5) + 'px' } }, item.label),
                    h('label', { style: { color: '#98989d', fontSize: px(11) + 'px' } }, item.shortcut || ''),
                  ]
                )
          )
        ),
      ]
    )
  },
}

/** 原生下拉（M3.2；props: {picker:{options,selected,x,y,width,scale,accent,accentFg}}）。
 *  与 AppMenu 同构：全屏透明接层负责点外收起，menu-popup/menu-item 复用既有
 *  控件层规则；选中行用主题 accent 内联高亮（sheet 无 .selected 规则）。 */
const AppPicker = {
  setup() {
    return { props: overlayProps, px: (n) => Math.round(n * (overlayProps.scale || 1)) }
  },
  render() {
    const { props, px } = this
    const p = props.picker || {}
    const opts = p.options || []
    const sel = typeof p.selected === 'number' ? p.selected : -1
    const accent = p.accent || '#1d1d1f'
    const accentFg = p.accentFg || '#ffffff'
    return h(
      'panel',
      {
        class: 'menu-overlay',
        style: {
          width: '100%',
          height: '100%',
          flexDirection: 'column',
          alignItems: 'flex-start',
          // x/y 已是宿主算好的物理像素（同 AppMenu 锚点口径，不再乘 scale）
          padding: (p.y || 0) + 'px 0 0 ' + (p.x || 0) + 'px',
        },
        onClick: () => act('picker.dismiss', ''),
      },
      [
        h(
          'panel',
          {
            class: 'menu-popup picker-popup',
            style: {
              width: (p.width || px(160)) + 'px',
              flexDirection: 'column',
              padding: px(4) + 'px',
            },
          },
          opts.map((o, i) =>
            h(
              'panel',
              {
                class: 'menu-item' + (i === sel ? ' selected' : '') + (o.disabled ? ' disabled' : ''),
                style: {
                  width: '100%',
                  height: px(26) + 'px',
                  flexShrink: 0,
                  flexDirection: 'row',
                  alignItems: 'center',
                  justifyContent: 'space-between',
                  gap: px(8) + 'px',
                  padding: '0 ' + px(10) + 'px',
                  ...(i === sel ? { background: accent, color: accentFg } : {}),
                },
                onClick: () => {
                  if (!o.disabled) act('picker.pick', JSON.stringify({ index: i }))
                },
              },
              [
                h('label', { style: { fontSize: px(12.5) + 'px' } }, o.label),
                i === sel ? h('label', { style: { fontSize: px(11) + 'px' } }, '✓') : null,
              ]
            )
          )
        ),
      ]
    )
  },
}

/** 对话框宿主（props: {kind}）：MessageBox 常挂（msgState 驱动）/ About 走 ui store */
const AppDialog = {
  setup() {
    const ui = useUi()
    return { ui, msgState }
  },
  render() {
    return h('panel', { class: 'dialog-root', style: { width: '100%', height: '100%' } }, [
      h(MessageBox),
      this.ui.aboutOpen ? h(AboutDialog) : null,
    ])
  },
}

// —— runtime 装载（app-entry 双形态：chrome 常驻 / overlay 临时）——

let app = null
let mode = '' // 'chrome' | 'overlay-menu' | 'overlay-dialog'
let overlayProps = reactive({})

function makeApp(root) {
  const a = renderer.createApp(root)
  a.component('Transition', Transition)
  a.component('TransitionGroup', TransitionGroup)
  a.config.errorHandler = shell.onError
  a.config.warnHandler = shell.onWarn
  a.use(createPinia())
  return a
}

const transport = createTransport(shell)

const VLINE = {
  /** chrome 装载（appshell 启动一次；对齐 ui-entry 双参形态 mount(name, propsJson)，
   *  name 忽略——chrome 是唯一常驻根） */
  mount(_name, propsJson) {
    mode = 'chrome'
    Object.assign(appState, JSON.parse(propsJson || '{}'))
    app = makeApp(AppRoot)
    app.mount(shell.makeRoot('ROOT'))
    return shell.join()
  },
  /** overlay 装载（menu|picker|dialog；独立 VlineApp 调用，propsJson = 场景参数） */
  mountOverlay(name, propsJson) {
    mode = name === 'menu' ? 'overlay-menu' : name === 'picker' ? 'overlay-picker' : 'overlay-dialog'
    overlayProps = reactive(JSON.parse(propsJson || '{}'))
    app = makeApp(
      mode === 'overlay-menu' ? AppMenu : mode === 'overlay-picker' ? AppPicker : AppDialog
    )
    // pinia 激活后再播种 about（useUi 需要活动 pinia）
    if (mode === 'overlay-dialog' && overlayProps.kind === 'about') {
      useUi().aboutOpen = true
      // 关于弹窗内存表占位快照（真实接线属桥通道阶段）
      memState.current = {
        hostWS: 0, hostPriv: 0, webWS: 0, webPriv: 0, webProcCount: 0, error: null,
      }
    }
    // 容器 tag = OVL（避开 ROOT 的全屏 chrome 底色规则——overlay 只画自己的
    // 弹层，底下的 chrome/编辑器透出）
    app.mount(shell.makeRoot('OVL'))
    return shell.join()
  },
  /** 宿主推送 app 状态（chrome 形态；响应式重渲染） */
  setProps(json) {
    Object.assign(appState, JSON.parse(json))
  },
  /** 宿主动作（chrome 形态）：编辑区点击收菜单 */
  act(json) {
    const o = JSON.parse(json)
    if (o.name === 'ui.clickAway' && mode === 'chrome') {
      appState.openMenu = -1
    }
  },
  /** 宿主请求确认弹窗（overlay-dialog 形态）：confirmBox → settle 后回 act answer */
  ask(json) {
    const o = JSON.parse(json)
    confirmBox(o.message, { title: o.title, danger: o.danger === true }).then((ok) => {
      act('answer', JSON.stringify({ tag: o.tag, ok }))
    })
  },
  /** 宿主转发 Escape（overlay-dialog 形态）：结算未决弹窗按「取消」 */
  esc() {
    settleMsgBox(false)
  },
  /** 桥通道探针（R1）：drainActs / takeOutbound / pushHost —— 见 ops-core.js */
  ...transport,
  diag() {
    let aboutOpen = false
    try {
      aboutOpen = useUi().aboutOpen
    } catch (e) {
      /* chrome 形态无 aboutOpen 关切 */
    }
    return JSON.stringify({
      mode,
      openMenu: appState.openMenu,
      tabs: appState.tabs.length,
      activeId: appState.activeId,
      msgOpen: msgState.current !== null,
      msgMessage: msgState.current ? msgState.current.message : '',
      aboutOpen,
      acts: ACTS.length,
      error: shell.errs.error,
      warn: shell.errs.warn,
    })
  },
  // 热修 §13 定稿语义（按类型派发 + 带坐标 + target=命中元素），见 ops-core.js
  imageState: shell.imageState,
  transitionEvent: shell.transitionEvent,
  animationEvent: shell.animationEvent,
  pumpTimers: () => timers.pump(),
  timerWaitMs: () => String(timers.waitMs()),
  setRects(json) {
    shell.setRects(JSON.parse(json))
    return shell.join()
  },
  tap: createTap(shell, { physicalOutside: true }),
  outsidePointer: createTap(shell),
  take: () => shell.take(),
  unmount() {
    try { app.unmount() } finally { timers.dispose() }
    return shell.join()
  },
}

globalThis.VLINE = VLINE
