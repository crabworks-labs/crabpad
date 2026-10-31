// 宿主环境 shim（E5 22 组件适配 → 桥通道阶段）：QuickJS 里不存在的浏览器 API 最小桩。
//
// 桥通道阶段语义（本轮）：`window.chrome.webview` 是**真实桥接口**——真实
// `ui/src/bridge/client.ts` 零改动经它发消息/收回包。postMessage 把消息推入
// `__vlineOut` 出站队列（宿主每帧排空）；addEventListener('message') 注册宿主→JS
// 派发回调（宿主调 `VLINE.pushHost(json)` 触发）。
//
// 其余仍为最小桩：HTMLElement 仅作 instanceof 判据；requestAnimationFrame 同步
// 直调（Transition 的 nextFrame 依赖）；console = 空实现（QuickJS 默认无 console
// 全局，而 bridge/client.send 无宿主分支会 console.warn——不挡会抛 ReferenceError
// 中断事件 handler 的状态变更）。
//
// 计时器：本文件的 setInterval/clearInterval 是**计数桩**（回调永不执行），
// setTimeout 仅在 QuickJS 无原版时补桩（node 环境保留真定时器供 tick() 驱动微任务）。
// 装了 editor-shim 的入口（chrome.js / crabpad.js）会在其后**无条件覆盖**成宿主逐帧
// pump 的真定时器队列（`__editorShimTick` / `__vlineAdvanceTimers` /
// `__vlineTimerWaitMs`）——组件内延时（naive 子菜单的 useDeferredTrue、菜单宽限期
// 收起）只在那些入口里生效。这里的守卫只保护没有 editor-shim 的入口。
// 顺序约束：本模块必须是入口的第一个 import。
//
// 血训：不得写 `var globalThis`（var 提升会遮蔽真正的全局 globalThis，赋值全落
// 局部变量，shim 静默失效——node/QuickJS 恒有 globalThis，直接赋值即可）。

globalThis.window = globalThis
globalThis.self = globalThis
globalThis.HTMLElement = class HTMLElement {}
// v-model 指令 beforeUpdate 会做 `getRootNode() instanceof Document/ShadowRoot`：
// QuickJS 无这两个全局，缺桩会在每次输入框值更新时抛 ReferenceError（冒烟
// diag 只剩栈没有消息）。桩仅作 instanceof 判据，isConnected 语义不参与。
globalThis.Document = class Document {}
globalThis.ShadowRoot = class ShadowRoot {}

// —— DOM 事件构造器桩（naive-ui 依赖链 evtd 使用）——
// evtd 在**模块求值期**执行 `Object.getOwnPropertyDescriptor(Event.prototype,
// 'currentTarget')`（delegate.js），QuickJS 无 Event/MouseEvent 等全局，缺桩
// 整个 bundle 求值即抛 ReferenceError。node/V8 自带 Event/CustomEvent，故逐个
// 补缺而非无条件覆盖（V 线检查器跑同一 bundle，须保住 V8 真实现）。
// 桩只承载事件对象的最小字段语义（宿主事件派发由 V 线自己的 tap/dispatch 承担）。
if (!globalThis.Event) {
  globalThis.Event = class Event {
    constructor(type, init) {
      this.type = String(type || '')
      this.bubbles = !!(init && init.bubbles)
      this.cancelable = !!(init && init.cancelable)
      this.composed = !!(init && init.composed)
      this.defaultPrevented = false
      this.eventPhase = 0
      this.target = null
      this.currentTarget = null
      this.timeStamp = 0
      this.isTrusted = false
    }
    preventDefault() { this.defaultPrevented = true }
    stopPropagation() {}
    stopImmediatePropagation() {}
    composedPath() { return [] }
  }
}
if (!globalThis.MouseEvent) {
  globalThis.MouseEvent = class MouseEvent extends globalThis.Event {
    constructor(type, init) {
      super(type, init)
      const o = init || {}
      this.clientX = o.clientX || 0
      this.clientY = o.clientY || 0
      this.screenX = o.screenX || 0
      this.screenY = o.screenY || 0
      this.button = o.button || 0
      this.buttons = o.buttons || 0
      this.detail = o.detail || 0
      this.relatedTarget = o.relatedTarget || null
    }
  }
}
if (!globalThis.CustomEvent) {
  globalThis.CustomEvent = class CustomEvent extends globalThis.Event {
    constructor(type, init) {
      super(type, init)
      this.detail = init && init.detail !== undefined ? init.detail : null
    }
  }
}
if (!globalThis.KeyboardEvent) {
  globalThis.KeyboardEvent = class KeyboardEvent extends globalThis.Event {
    constructor(type, init) {
      super(type, init)
      const o = init || {}
      this.key = o.key || ''
      this.code = o.code || ''
      this.keyCode = o.keyCode || 0
      this.altKey = !!o.altKey
      this.ctrlKey = !!o.ctrlKey
      this.metaKey = !!o.metaKey
      this.shiftKey = !!o.shiftKey
      this.repeat = !!o.repeat
    }
  }
}

// —— navigator 桩（naive-ui 的 browser 探测在**模块求值期**读）——
// `_utils/env/browser.mjs` 读 navigator.userAgent、vooks `use-is-ios` 读
// navigator.platform；QuickJS 无 navigator，缺桩同样在 bundle 求值即抛。
// UA 不宣称 Chrome/Firefox/Safari/Node：naive 的浏览器分支（如 Input 的
// safari 专用样式）一个都不命中，容器按中性路径走。V8 自带 navigator
// （userAgent 含 Node.js），保留真实现。
if (!globalThis.navigator) {
  globalThis.navigator = {
    userAgent: 'Mozilla/5.0 (Windows NT 10.0; Win64; x64) CrabPad/1.0',
    platform: 'Win32',
    language: 'zh-CN',
    languages: ['zh-CN', 'zh', 'en'],
    maxTouchPoints: 0,
    onLine: true,
    cookieEnabled: false,
  }
}

// —— document 桩（vooks 字体就绪探测 + naive 浏览器判定）——
// vooks 的 use-font-ready 在**模块求值期**执行
// `document.fonts.ready`（守卫只看 typeof window），QuickJS 无 document 即抛，
// 整个 bundle 求值中断。`fonts.ready === undefined` 让该模块走「字体已就绪」
// 同步路径（正好符合：字体由 Rust 侧 load_bundled_fonts 预装，没有异步加载）。
// createElement 只服务 `"MozBoxSizing" in document.createElement("div").style`
// 这类能力探测；真 DOM 操作由 V 线假 DOM（ui-entry.js 的 nodeOps）承担。
if (!globalThis.document) {
  const stubStyle = () => ({
    setProperty() {},
    removeProperty() {},
    getPropertyValue() { return '' },
  })
  const stubElement = () => ({
    style: stubStyle(),
    // App.vue 主题 watch 写 `documentElement.dataset.theme`；插件主题样式
    // 挂载还用到 createElement("style")/head.appendChild（空操作即可）。
    dataset: {},
    classList: { add() {}, remove() {}, toggle() {}, contains() { return false } },
    setAttribute() {},
    removeAttribute() {},
    appendChild() {},
    removeChild() {},
    addEventListener() {},
    removeEventListener() {},
    querySelector() { return null },
    // vueuc Follower 的 `ensureViewBoundingRect()` 会在 document 里找不到
    // `#v-binder-view-measurer` 时现建一个 div 并读它的 rect（getRect 用它
    // 把 right/bottom 归一成「距视口」。几何由 VLINE.setRects 回传）。
    getBoundingClientRect() {
      const vp = globalThis.__vlineViewport || { w: 0, h: 0 }
      return { x: 0, y: 0, left: 0, top: 0, width: vp.w, height: vp.h, right: vp.w, bottom: vp.h }
    },
  })
  globalThis.document = {
    nodeType: 9,
    fonts: {},
    activeElement: null,
    fullscreenElement: null,
    // baseURI 必须与 editor-shim 的同键取值一致：本桩在 import 顺序上**先跑**，
    // 两个 `if (!document)` 守卫是「先建者胜」，editor-shim 那份富桩因此不再生效。
    // plugins/host.ts 在**模块求值期**算 `new URL('plugins/', document.baseURI)`——
    // 缺这个键，QuickJS 走 editor-shim 的 URL 桩（base 为空不抛，拼出裸相对路径），
    // Node 侧检查器（check-app / check-kernel 用真 URL）当场抛 Invalid URL 中断装载。
    baseURI: 'https://app.local/',
    head: stubElement(),
    body: stubElement(),
    // App.vue 的主题 watch 无条件写 `documentElement.style`（setProperty 注入
    // --ui-font/--ui-font-size）。此前这里给 null ⇒ 每个应用启动即抛
    // 「cannot read property 'style' of null」并被 Vue errorHandler 吞进 diag。
    // 真值由 Rust CSS 层解析，这里的写入是空操作。
    documentElement: stubElement(),
    createElement: stubElement,
    createTextNode: () => ({ textContent: '' }),
    createEvent: () => ({ initEvent() {} }),
    getElementById: () => null,
    querySelector: () => null,
    querySelectorAll: () => [],
    addEventListener() {},
    removeEventListener() {},
  }
}
// `getComputedStyle`（vueuc Binder 的 `getScrollParent` 沿 parentNode 链读
// overflow，用于登记滚动同步监听）。原生侧滚动由引擎自己处理，这里一律
// 「无滚动祖先」——否则会把 document/ROOT 当成滚动容器。
if (typeof globalThis.getComputedStyle !== 'function') {
  globalThis.getComputedStyle = () => ({
    overflow: '', overflowX: '', overflowY: '',
    position: '', display: '', visibility: '',
    getPropertyValue() { return '' },
  })
}
// —— ResizeObserver（vueuc 的 delegate 在**模块求值期**构造 observer）——
// `window.ResizeObserver` 存在时不会退回 @juggle 的 MutationObserver 实现
// （后者要 document.createTextNode + MutationObserver，QuickJS 都没有）。
// 宿主侧布局是同步的，没有「内容区尺寸变化」的推送源；但浮层定位**要**这个
// 回调（naive 的 useOnResize → follower.syncPosition）：VLINE.setRects 回传
// 新几何后由 `__vlineFlushResizeObservers()` 主动拍一拍，等价浏览器在 resize
// 帧发出的通知。entries 只带 target（naive 侧只读 target 触发 syncPosition）。
if (!globalThis.ResizeObserver) {
  globalThis.__vlineResizeObservers = []
  globalThis.ResizeObserver = class ResizeObserver {
    constructor(cb) {
      this.__cb = cb
      this.__els = []
      globalThis.__vlineResizeObservers.push(this)
    }
    observe(el) { if (el && !this.__els.includes(el)) this.__els.push(el) }
    unobserve(el) {
      const i = this.__els.indexOf(el)
      if (i >= 0) this.__els.splice(i, 1)
    }
    disconnect() { this.__els.length = 0 }
  }
}
if (typeof globalThis.__vlineFlushResizeObservers !== 'function') {
  globalThis.__vlineFlushResizeObservers = () => {
    const list = globalThis.__vlineResizeObservers || []
    // 先快照：回调里注册/注销（watch 换元素）不得扰动本轮遍历
    for (const ro of list.slice()) {
      if (!ro.__els.length) continue
      try {
        ro.__cb(ro.__els.map((target) => ({ target, contentRect: target.getBoundingClientRect() })))
      } catch (e) {
        // 单个 observer 的异常不得中断其余（与 Vue errorHandler 隔离同语义）
        if (globalThis.console && globalThis.console.error) globalThis.console.error(e)
      }
    }
  }
}
// naive/vueuc 的「设备像素比」探测：`"chrome" in window` 命中后会读它（缺省
// undefined 会把数值算成 NaN）。V 线布局/绘制全走逻辑 px，恒为 1。
if (!globalThis.devicePixelRatio) globalThis.devicePixelRatio = 1

// —— chrome.webview 真实桥（本轮新增）——
// 消息协议与老架构 WebView2 完全一致：postMessage 收**对象**（不是 JSON 串；
// 老架构血训：字符串载荷会被再编码导致宿主白名单外静默忽略——这里同样只
// 接受对象，序列化统一由宿主侧做）。
globalThis.__vlineOut = []
globalThis.__vlineInHandlers = []
globalThis.chrome = globalThis.chrome || {}
globalThis.chrome.webview = {
  postMessage(msg) {
    // 只收对象：桥协议载荷恒为对象（{t:'fileOpen',...}）；字符串/其他静默丢弃
    if (msg !== null && typeof msg === 'object') globalThis.__vlineOut.push(msg)
  },
  addEventListener(type, fn) {
    if (type === 'message' && typeof fn === 'function') globalThis.__vlineInHandlers.push(fn)
  },
  removeEventListener(type, fn) {
    if (type !== 'message') return
    const i = globalThis.__vlineInHandlers.indexOf(fn)
    if (i >= 0) globalThis.__vlineInHandlers.splice(i, 1)
  },
}

// —— window 事件注册表（vueuc Binder 的 `on('resize', window, …)`）——
// evtd 只把「window 级 handler」交给 `window.addEventListener`，且派发时要求
// `eventPhase === 2`（真窗口事件在 window 上是 target 相位）。宿主没有 DOM
// 事件流，故由 `__vlineDispatchWindow(type)` 合成一个 target 相位事件来触发
// （VLINE.setRects 在写完几何后调用）。原生实现若存在仍照常转发，不改变 V8
// 检查器语义。
globalThis.__vlineWindowHandlers = globalThis.__vlineWindowHandlers || {}
if (typeof globalThis.__vlineDispatchWindow !== 'function') {
  globalThis.__vlineDispatchWindow = (type) => {
    const set = globalThis.__vlineWindowHandlers[type]
    if (!set || !set.size) return 0
    const ev = {
      type,
      eventPhase: 2,
      bubbles: false,
      cancelable: false,
      defaultPrevented: false,
      target: null,
      currentTarget: null,
      composedPath() { return [] },
      preventDefault() { this.defaultPrevented = true },
      stopPropagation() {},
      stopImmediatePropagation() {},
    }
    let n = 0
    for (const fn of [...set]) {
      try {
        fn(ev)
        n++
      } catch (e) {
        if (globalThis.console && globalThis.console.error) globalThis.console.error(e)
      }
    }
    return n
  }
}
{
  const handlers = globalThis.__vlineWindowHandlers
  const nativeAdd = typeof globalThis.addEventListener === 'function'
    ? globalThis.addEventListener.bind(globalThis)
    : null
  const nativeRemove = typeof globalThis.removeEventListener === 'function'
    ? globalThis.removeEventListener.bind(globalThis)
    : null
  globalThis.addEventListener = (type, fn, opts) => {
    if (typeof fn === 'function') {
      ;(handlers[type] || (handlers[type] = new Set())).add(fn)
    }
    if (nativeAdd) nativeAdd(type, fn, opts)
  }
  globalThis.removeEventListener = (type, fn, opts) => {
    if (handlers[type]) handlers[type].delete(fn)
    if (nativeRemove) nativeRemove(type, fn, opts)
  }
}
if (!globalThis.requestAnimationFrame) globalThis.requestAnimationFrame = (fn) => fn()
if (!globalThis.cancelAnimationFrame) globalThis.cancelAnimationFrame = () => {}
if (!globalThis.performance) globalThis.performance = { now: () => 0 }
if (!globalThis.console) {
  globalThis.console = {
    log() {},
    info() {},
    warn() {},
    error() {},
    debug() {},
    trace() {},
  }
}

// 计时器桩（AboutDialog 等需要 onMounted 清洁退出验证）；计数归 scene diag 可读。
globalThis.__vlineTimers = { setInterval: 0, clearInterval: 0 }
let __timerId = 0
// setInterval 无差别替换计数桩（回调永不执行；组件适配期轮询逻辑不在此执行，
// 真实定时由「桥通道 QuickJS 化」阶段宿主驱动）。
globalThis.setInterval = () => {
  globalThis.__vlineTimers.setInterval++
  return ++__timerId
}
globalThis.clearInterval = () => {
  globalThis.__vlineTimers.clearInterval++
}
// setTimeout 仅在 QuickJS 无原版时补桩——node 环境保留真定时器供 tick() 驱动微任务
if (!globalThis.setTimeout) {
  globalThis.setTimeout = (fn) => {
    globalThis.__vlineTimers.setTimeout = (globalThis.__vlineTimers.setTimeout || 0) + 1
    return ++__timerId
  }
  globalThis.clearTimeout = () => {
    globalThis.__vlineTimers.clearTimeout = (globalThis.__vlineTimers.clearTimeout || 0) + 1
  }
}