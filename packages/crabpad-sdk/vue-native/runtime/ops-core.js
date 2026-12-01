// 控件层机制壳（第十五批 B）：五个 *-entry.js 共用的 ops 通道 + 假 DOM 装配 +
// 宿主↔JS 三件套（drainActs / takeOutbound / pushHost）+ 事件派发（tap）。
//
// 为什么抽这一层：vline/ui/chrome/app 四个入口各自内联了一份 nodeOps + patchProp
// （合计约 700 行），且**已经腐烂**——都缺 setScopeId / cloneNode /
// insertStaticContent（R3 查找面板首挂即炸的那三条），改一处要同步四处。
// app-full 是唯一跟得上 renderer-ops.js 的那份，其余四份是它的旧化石。
// 现在入口只留「自己的根组件 + 自己的探针」，机制全部经本模块 → renderer-ops.js。
//
// op 流不变性（本次合并的判据）：createDomOps/createPatchProp 相对旧内联版多出来的
// 行只写假 DOM 的元素面（focus/事件监听登记表、value/selectedIndex 同步），
// 不推 ops；唯一新增的 op 通道是 insertStaticContent（旧内联版**根本没有**这条
// 接口，命中即抛 TypeError），属补齐而非改变。
//
// 约定：ops / ACTS 数组**只清空不替换**（`length = 0`），入口里的 syncInputs 等
// 直接 push 到同一个数组实例，因此解构出来的引用长期有效。

import { createDomOps, createPatchProp, dispatchDomEvent, handlerFns, formatError } from './renderer-ops.js'

/** ops 流分隔符（与 crates/crabpad-runtime/src/vline/tree.rs 严格镜像）：\x1e 分 op，\x1f 分字段。
 *  `SEP_OPS` 不外露——入口要拼帧一律走 shell.join()/shell.take()，只有私有 prop
 *  （`__inputValue`/`__selectedLabel` 那类）才需要按字段拼，故只导出 SEP_F。 */
const SEP_OPS = '\x1e'
export const SEP_F = '\x1f'

/** prop 值字符串化：函数/空值落成 `-`（Rust 侧按「不可序列化」处理，事件即由此产生） */
const fmt = (v) => (typeof v === 'function' || v == null ? '-' : String(v))

/**
 * 建一套壳：ops 队列 + handler 登记表 + 动作队列 + 完整 RendererOptions。
 *
 * 返回值里的 `nodeOps` / `patchProp` 直接喂 createRenderer：
 *   const renderer = createRenderer({ patchProp: shell.patchProp, ...shell.nodeOps })
 */
export function createShell(options = {}) {
  const ops = []
  const HANDLERS = new Map() // id → { onXxx: fn }
  const ACTS = [] // {name, arg} JS → 宿主动作队列
  /** 渲染期错误/告警（QuickJS 无 stderr 观感，经 VLINE.diag 暴露给 Rust 断言） */
  const errs = { error: '', warn: '' }

  const pushOp = (s) => ops.push(s)
  /** JS → 宿主事件 push（arg 须已字符串化） */
  const act = (name, arg) => ACTS.push({ name, arg: arg == null ? '' : String(arg) })

  // Teleport 的字符串目标（naive 浮层缺省 `'body'`）解析到挂载根：入口常在
  // createDomOps **之后**才建容器，故按引用惰性取值（见 domOps 的 getRoot）。
  const rootRef = { node: null }
  const domOps = createDomOps({ SEP_F, pushOp, handlers: HANDLERS, fmt, getRoot: () => rootRef.node,
    requestFilePicker: options.requestFilePicker,
    onError: errors => { errs.error = errors.join(' ;; ') } })
  const patchProp = createPatchProp({ SEP_F, pushOp, handlers: HANDLERS, fmt, setInnerHTML: domOps.setInnerHTML })

  const shell = {
    ops,
    HANDLERS,
    ACTS,
    errs,
    act,
    nodeOps: domOps.nodeOps,
    byId: domOps.byId,
    /** 建挂载根并登记为 Teleport 的 `'body'` 目标（恒占 id=1，见 renderer-ops） */
    makeRoot(tag) {
      rootRef.node = domOps.makeRoot(tag)
      return rootRef.node
    },
    patchProp,
    /** Publish a complete logical-pixel frame before position/viewport/size callbacks. */
    setRects(data) {
      const number = value => { const result = Number(value); return Number.isFinite(result) ? result : 0 }
      const viewport = { w: number(data.w), h: number(data.h) }
      const viewportChanged = globalThis.__vlineViewport?.w !== viewport.w || globalThis.__vlineViewport?.h !== viewport.h
      globalThis.__vlineViewport = viewport
      globalThis.innerWidth = viewport.w
      globalThis.innerHeight = viewport.h
      const measured = []
      for (const [id, rect] of Object.entries(data.rects || {})) {
        const el = domOps.byId.get(Number(id))
        if (!el || !Array.isArray(rect) || rect.length !== 4) continue
        const next = rect.map(number)
        el.__setLayoutSize(data.sizes?.[id])
        const previous = el.__rect
        if (!previous || previous.some((value, index) => value !== next[index])) el.__rect = next
        measured.push(el)
      }
      shell.scrollState(data.scrolls || {})
      for (const [id, frame] of Object.entries(data.frames || {})) domOps.byId.get(Number(id))?.__setNativeFrame(frame)
      const notified = new Set()
      for (const el of measured) el.__flushNativeGeometry(notified)
      if (viewportChanged) globalThis.__vlineDispatchWindow?.('resize')
      globalThis.__vlineFlushResizeObservers?.()
    },
    scrollState(states) {
      if (!states || typeof states !== 'object' || Array.isArray(states)
        || Object.entries(states).some(([id, state]) => !/^[1-9]\d*$/.test(id)
          || !Array.isArray(state) || state.length !== 4 || state.some(value => !Number.isFinite(value) || value < 0))) {
        throw new Error('Invalid scroll-state payload')
      }
      const changed = []
      for (const [id, state] of Object.entries(states)) {
        const el = domOps.byId.get(Number(id))
        let current = el
        const seen = new Set()
        while (current && current !== rootRef.node && !seen.has(current)) {
          seen.add(current)
          const parent = current.__parent
          current = parent?.__children?.includes(current) ? parent : null
        }
        if (!rootRef.node || current !== rootRef.node || !el?.__setScrollState) continue
        if (el.__setScrollState(state)) changed.push(el)
      }
      for (const el of changed) dispatchDomEvent(el, { type:'scroll', bubbles:false, cancelable:false }, HANDLERS,
        errors => { errs.error = errors.join(' ;; ') })
    },
    imageState(json) {
      const states = JSON.parse(json)
      if (!Array.isArray(states) || states.some(state => !state || !Number.isSafeInteger(state.id)
        || !Number.isSafeInteger(state.request) || state.request < 0
        || typeof state.generation !== 'string' || !/^\d+:\d+$/.test(state.generation)
        || !['pending', 'ready', 'failed', 'empty'].includes(state.status)
        || !Number.isFinite(state.width) || !Number.isFinite(state.height)
        || (state.status === 'ready' ? state.width <= 0 || state.height <= 0 : state.width !== 0 || state.height !== 0))) {
        throw new Error('Invalid image-state payload')
      }
      for (const state of states) {
        const el = domOps.byId.get(state.id)
        if (!el?.__resetImageSource || state.request !== el.__imageRequest) continue
        let current = el
        const seen = new Set()
        while (current && current !== rootRef.node && !seen.has(current)) {
          seen.add(current)
          const parent = current.__parent
          current = parent?.__children?.includes(current) ? parent : null
        }
        if (!rootRef.node || current !== rootRef.node) continue
        const previous = el.__imageState
        if (previous.generation) {
          const [owner, revision] = state.generation.split(':').map(BigInt)
          const [oldOwner, oldRevision] = previous.generation.split(':').map(BigInt)
          if (owner < oldOwner || (owner === oldOwner && revision < oldRevision)) continue
          if (previous.generation === state.generation && (previous.status === state.status
            || ['ready', 'failed'].includes(previous.status))) continue
        }
        el.__imageState = { status: state.status, width: state.width, height: state.height, generation: state.generation }
        const type = state.status === 'ready' ? 'load' : state.status === 'failed' ? 'error' : null
        if (type) {
          if (type === 'error') errs.warn = `image#${state.id}: ${state.error || 'image decode failed'}`
          dispatchDomEvent(el, { type, bubbles: false, cancelable: false }, HANDLERS,
            errors => { errs.error = errors.join(' ;; ') })
        }
      }
      return ''
    },
    transitionEvent(json) {
      const data = JSON.parse(json)
      if (!data || !Number.isSafeInteger(data.id) || data.id <= 0
        || !['transitionrun', 'transitionstart', 'transitionend', 'transitioncancel'].includes(data.type)
        || typeof data.propertyName !== 'string' || !/^[a-z][a-z-]{0,63}$/.test(data.propertyName)
        || !Number.isFinite(data.elapsedTime) || data.elapsedTime < 0 || data.elapsedTime > 86400) {
        throw new Error('Invalid transition-event payload')
      }
      const el = domOps.byId.get(data.id)
      let current = el
      const seen = new Set()
      while (current && current !== rootRef.node && !seen.has(current)) {
        seen.add(current)
        const parent = current.__parent
        current = parent?.__children?.includes(current) ? parent : null
      }
      if (!rootRef.node || current !== rootRef.node) return ''
      dispatchDomEvent(el, { type: data.type, propertyName: data.propertyName, elapsedTime: data.elapsedTime,
        pseudoElement: '', bubbles: true, cancelable: false }, HANDLERS,
      errors => { errs.error = errors.join(' ;; ') })
      return ''
    },
    animationEvent(json) {
      const data = JSON.parse(json)
      if (!data || !Number.isSafeInteger(data.id) || data.id <= 0
        || !['animationstart', 'animationiteration', 'animationend', 'animationcancel'].includes(data.type)
        || typeof data.animationName !== 'string' || !/^[_a-z-][_a-z0-9-]{0,127}$/i.test(data.animationName)
        || !Number.isFinite(data.elapsedTime) || data.elapsedTime < 0 || data.elapsedTime > 86400 * 1000000) {
        throw new Error('Invalid animation-event payload')
      }
      const el = domOps.byId.get(data.id)
      let current = el
      const seen = new Set()
      while (current && current !== rootRef.node && !seen.has(current)) {
        seen.add(current)
        const parent = current.__parent
        current = parent?.__children?.includes(current) ? parent : null
      }
      if (!rootRef.node || current !== rootRef.node) return ''
      dispatchDomEvent(el, { type: data.type, animationName: data.animationName, elapsedTime: data.elapsedTime,
        pseudoElement: '', bubbles: true, cancelable: false }, HANDLERS,
      errors => { errs.error = errors.join(' ;; ') })
      return ''
    },
    /** 首帧串（**不清队列**）：宿主 VlineApp::new_with 丢弃 mount 的返回值，
     *  随后靠 take() 取 ops —— 所以在 mount 里清空队列等于把首帧丢掉。
     *  返回它只为 Node 侧预检/冒烟能直接断言。 */
    join() {
      return ops.join(SEP_OPS)
    },
    /** 排空 ops 队列 → 一帧 ops 串（宿主 take 的 JS 侧等价物） */
    take(beforeTake) {
      domOps.releaseRemoved()
      beforeTake?.()
      if (!ops.length) return ''
      const s = ops.join(SEP_OPS)
      ops.length = 0
      return s
    },
    /** Vue app.config.errorHandler / warnHandler 的落点（四个入口同实现） */
    onError: (e) => {
      errs.error = formatError(e)
    },
    onWarn: (m) => {
      errs.warn = String(m)
    },
  }
  return shell
}

/**
 * 宿主↔JS 通道（app / chrome / app-full 三个常驻壳入口共用，逐字节同旧内联版）。
 *
 * ui-entry / vline-entry 没有 ACTS 队列（工装档不向宿主发动作），故不装这套。
 * 出站队列 `__vlineOut` 与监听器表 `__vlineInHandlers` 由 host-shims.js 的
 * chrome.webview 桥承接（真实 ui/src/bridge/client.ts 零改动经它收发）。
 */
export function createTransport(shell) {
  const { ACTS, errs } = shell
  return {
    /** JS → 宿主动作队列（数组 JSON，取完清空） */
    drainActs() {
      if (!ACTS.length) return '[]'
      const s = JSON.stringify(ACTS.slice())
      ACTS.length = 0
      return s
    },
    /** 排空桥出站队列（真实链路 Rust take_outbound 的 JS 侧等价物） */
    takeOutbound() {
      const q = globalThis.__vlineOut
      if (!q || !q.length) return '[]'
      const s = JSON.stringify(q.slice())
      q.length = 0
      return s
    },
    /** 宿主回包派发给已注册监听器，返回命中数（真实链路 Rust push_host） */
    pushHost(json) {
      const obj = typeof json === 'string' ? JSON.parse(json) : json
      let n = 0
      for (const fn of globalThis.__vlineInHandlers || []) {
        try {
          fn({ data: obj })
          n++
        } catch (e) {
          errs.error = formatError(e)
        }
      }
      return n
    },
  }
}

/**
 * 事件派发（热修 §13 定稿语义，五个入口统一）。
 *
 * 三条都是血训换来的，退回旧写法会复发：
 *  ① **按类型取一个 handler**。旧实现跑遍该节点所有 on\*，只挂 `@contextmenu` 的
 *    `.editor-host-split` 因此被当成左键目标，点编辑区任何一处都开一个浮层。
 *  ② **合成事件带坐标**。缺 clientX/clientY 时浮层按 (0,0) 定位。
 *  ③ **target = 命中的假 DOM 元素**。`target: null` 会让 v-model 的
 *    `e.target.value` 与 `.self` 之类修饰符静默失效（冒烟实证：overlay
 *    `@mousedown.self` 曾 tap 后零效果）；currentTarget 沿捕获/冒泡路径变化，
 *    `.self` 只在当前节点就是实际命中元素时通过。
 *
 * @param arg 形态 '{"type":"mousedown","x":123,"y":45}'；无参/畸形 = 按 click
 */
export function createTap(shell, { physicalOutside = false } = {}) {
  const { HANDLERS, byId, errs } = shell
  return (id, arg) => {
    let ev = {}
    try {
      ev = JSON.parse(String(arg || '{}')) || {}
    } catch (e) {
      /* 无参/畸形参数 = 旧口径，按 click 派发 */
    }
    const type = String(ev.type || 'click')
    const el = byId.get(Number(id)) || null
    const e = {
      type,
      bubbles: !['focus', 'blur', 'mouseenter', 'mouseleave', 'pointerenter', 'pointerleave'].includes(type),
      cancelable: true,
      button: Number(ev.button) || 0,
      buttons: Number(ev.buttons) || 0,
      detail: Number(ev.detail) || 0,
      // The product's compatibility tap chain supplies control-local press
      // events; the outside directive uses the physical edges instead.
      __vlineTapPress: physicalOutside && (type === 'mousedown' || type === 'mouseup'),
      ctrlKey: !!ev.ctrl,
      shiftKey: !!ev.shift,
      altKey: !!ev.alt,
      metaKey: !!ev.meta,
      clientX: Number(ev.x) || 0,
      clientY: Number(ev.y) || 0,
      // 拖拽面（Tree::drag_capable）：宿主按命中节点矩形算好的 0..1 比例。
      // 假 DOM 的 getBoundingClientRect 在几何回传前恒零，组件只能读这个。
      ratio: typeof ev.ratio === 'number' ? ev.ratio : undefined,
      // currentTarget 由统一事件路径在每个节点进入时设置。
      target: el,
      currentTarget: el,
    }
    if (el) {
      return dispatchDomEvent(el, e, HANDLERS, (errors) => {
        errs.error = errors.join(' ;; ') + ' | in-tap#' + id + ' ' + type
      })
    }
    // 节点不在 id 表里（宿主用了尚未回收的 id）：退化为只叫 handlers 表
    const hs = HANDLERS.get(Number(id)) || HANDLERS.get(id)
    const key = 'on' + type.charAt(0).toUpperCase() + type.slice(1)
    const report = (err) => {
      errs.error = formatError(err) + ' | in-tap#' + id + ' ' + type
    }
    let n = 0
    for (const fn of handlerFns(hs && hs[key])) {
      try {
        const result = fn(e)
        if (result && typeof result.then === 'function') {
          Promise.resolve(result).then(undefined, report)
        }
        n += 1
      } catch (err) {
        report(err)
      }
    }
    return n
  }
}
