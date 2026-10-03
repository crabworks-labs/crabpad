// 宿主环境 shim（E5 22 组件适配）：QuickJS 里不存在的浏览器 API 最小桩。
//
// 组件适配期语义：window.addEventListener 等为 no-op 存根（真实接线在
// 「桥通道 QuickJS 化」阶段接 Rust 宿主）；HTMLElement 仅作 instanceof 判据；
// requestAnimationFrame 同步直调（Transition 的 nextFrame 依赖）；
// console = 空实现（QuickJS 默认无 console 全局，而 bridge/client.send 无宿主
// 分支会 console.warn——不挡会抛 ReferenceError 中断事件 handler 的状态变更）。
// 计时器（setInterval/clearInterval）计数桩——组件 onMounted 启动的轮询不真
// 执行回调（真实定时由宿主驱动）；setTimeout 仅在 QuickJS 无原版时补桩（node
// 环境保留真 setTimeout 供 tick() 使用）。顺序约束：本模块必须是 ui-entry.js
// 的第一个 import（Vue runtime-dom 加载时有 typeof document 防护，但组件
// onMounted 才碰这些 API——仍保序兜底）。
//
// 血训：不得写 `var globalThis`（var 提升会遮蔽真正的全局 globalThis，赋值全落
// 局部变量，shim 静默失效——node/QuickJS 恒有 globalThis，直接赋值即可）。

globalThis.window = globalThis
globalThis.self = globalThis
globalThis.HTMLElement = class HTMLElement {}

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