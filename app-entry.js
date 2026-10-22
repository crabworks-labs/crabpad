// V 线 App 骨架入口（E5「App 骨架批次」）：chrome（菜单/标签/状态栏）× Vue3
// createRenderer → 结构化 ops；真实组件复用 MessageBox / AboutDialog / FileIcon
//（源码零改动，与 ui-entry 同一编译链）。
//
// 与 ui-entry 的分工：ui-entry = 单组件适配工装（每场景独立 runtime）；
// app-entry = 常驻 chrome 树 + overlay 层装载（弹窗/菜单下拉每层独立 VlineApp，
// 沿用「每场景独立 QuickJS runtime」的既定隔离模式——单 renderer 双 app 树
// 会产生第二个不可达根，不可行）。
//
// ops 协议与 vline-entry.js / ui-entry.js 完全同构（\x1e 分隔 op / \x1f 分隔字段）。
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

import './host-shims.js'
import { createRenderer, h, reactive } from 'vue'
import { createPinia } from 'pinia'
import MessageBox from 'D:/cache/code_agent/workspace/te/ui/src/components/MessageBox.vue'
import AboutDialog from 'D:/cache/code_agent/workspace/te/ui/src/components/AboutDialog.vue'
import FileIcon from 'D:/cache/code_agent/workspace/te/ui/src/components/FileIcon.vue'
import { msgState, confirmBox, settleMsgBox } from 'D:/cache/code_agent/workspace/te/ui/src/msgbox'
import { memState } from 'D:/cache/code_agent/workspace/te/ui/src/aboutMem'
import { useUi } from 'D:/cache/code_agent/workspace/te/ui/src/stores/ui'

const SEP_OPS = '\x1e'
const SEP_F = '\x1f'
let ops = []
let nodeId = 0
const HANDLERS = new Map() // id → { key: fn }
const ACTS = [] // {name, arg} 事件队列（drainActs 消费）
let lastError = ''
let lastWarn = ''

const fmt = (v) => {
  if (typeof v === 'function' || v == null) return '-'
  return String(v)
}

/** 事件 push（JS → 宿主；arg 须已字符串化） */
function act(name, arg) {
  ACTS.push({ name, arg: arg == null ? '' : String(arg) })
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

const NoopTransition = {
  props: ['name', 'mode'],
  setup(props, { slots }) {
    return () => (slots.default ? slots.default() : null)
  },
}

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
  a.use(createPinia())
  return a
}

const VLINE = {
  /** chrome 装载（appshell 启动一次；对齐 ui-entry 双参形态 mount(name, propsJson)，
   *  name 忽略——chrome 是唯一常驻根） */
  mount(_name, propsJson) {
    mode = 'chrome'
    Object.assign(appState, JSON.parse(propsJson || '{}'))
    app = makeApp(AppRoot)
    ops.push(`c${SEP_F}1${SEP_F}ROOT`)
    nodeId = 1 // ROOT 占 id=1（血训：不设会让 Vue createElement 复用 id=1）
    app.mount(container)
    return ops.join(SEP_OPS)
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
    ops.push(`c${SEP_F}1${SEP_F}OVL`)
    nodeId = 1
    app.mount(container)
    return ops.join(SEP_OPS)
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
  /** JS → 宿主事件队列（数组 JSON；清空） */
  drainActs() {
    if (!ACTS.length) return '[]'
    const s = JSON.stringify(ACTS.slice())
    ACTS.length = 0
    return s
  },
  /** 桥通道探针（R1）：排空出站队列（宿主 take_outbound 的 JS 侧等价物，
   * 供 Node 预检/冒烟直接断言；真实链路由 Rust take_outbound 消费） */
  takeOutbound() {
    if (!globalThis.__vlineOut || !globalThis.__vlineOut.length) return '[]'
    const s = JSON.stringify(globalThis.__vlineOut.slice())
    globalThis.__vlineOut.length = 0
    return s
  },
  /** 桥通道探针（R1）：把宿主回包派发给已注册监听器——供 Node 预检直调
   *（真实链路走 Rust push_host，等价语义） */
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
      // 合成事件：Vue 修饰符（.self/.prevent/.stop）依赖 ev.target——
      // target===currentTarget 使 .self 通过（假 DOM 无冒泡，命中节点即当前目标）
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
