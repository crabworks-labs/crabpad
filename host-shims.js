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
// 计时器：setInterval/clearInterval 仍是**计数桩**（回调不执行）——组件的轮询
//（如会议 5s 状态兜底）改由宿主 pump 定时驱动，见 app-entry.js 的 __vlineTick。
// setTimeout 仅在 QuickJS 无原版时补桩（node 环境保留真 setTimeout 供 tick() 使用）。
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

if (!globalThis.addEventListener) globalThis.addEventListener = () => {}
if (!globalThis.removeEventListener) globalThis.removeEventListener = () => {}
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