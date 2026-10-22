// V 线真实组件适配入口（E5 22 组件适配）：组件注册表 + 场景脚本。
//
// 断言目标（「UI 端不重写」）：te/ui/src/components/*.vue 源码零改动，
// 经 @vue/compiler-sfc 编译 + createRenderer 自定义渲染器 + pinia，在 QuickJS +
// Taffy + wgpu 下完成 装载 → 渲染 → 交互（tap）→ 响应式更新 闭环。
// 依赖面：vue 运行时 + pinia + 组件源码（含其 store/i18n/纯逻辑依赖）；桥命令
// 在 QuickJS 下静默丢弃（bridge/client 对 window.chrome 走可选链短路），
// 「桥通道 QuickJS 化」是后续独立阶段（E5 §9 第 3 步）。
//
// 组件工装协议（与 Rust 侧 VlineApp::new_scene / --shot-ui 场景表镜像）：
//   VLINE.mount(name, propsJson) —— 装载组件（Rust 每场景独立 QuickJS runtime）
//   场景动作（openConfirm 等）—— 按组件场景自定；带参动作走 setProps/memTick 等
//   VLINE.tap(id)/take()/diag()/unmount()
//
// 根组件 = 薄包装（render 返回 h(Component, {...sceneProps})）：props 经响应式
// 对象注入——场景可用 setProps() 换 props 触发重渲染（FileIcon 换扩展名等）。
// 包装渲染只有 1 个 vnode，不引入额外节点层。
//
// ops 协议与 vline-entry.js 完全同构（\x1e 分隔 op / \x1f 分隔字段）。

import './host-shims.js'
import { createRenderer, nextTick, h, reactive } from 'vue'
import { createPinia } from 'pinia'
import AboutDialog from 'D:/cache/code_agent/workspace/te/ui/src/components/AboutDialog.vue'
import FileIcon from 'D:/cache/code_agent/workspace/te/ui/src/components/FileIcon.vue'
import MessageBox from 'D:/cache/code_agent/workspace/te/ui/src/components/MessageBox.vue'
import RecoveryBanner from 'D:/cache/code_agent/workspace/te/ui/src/components/RecoveryBanner.vue'
import { memState } from 'D:/cache/code_agent/workspace/te/ui/src/aboutMem'
import { msgState, confirmBox } from 'D:/cache/code_agent/workspace/te/ui/src/msgbox'
import { useDocuments } from 'D:/cache/code_agent/workspace/te/ui/src/stores/documents'
import { useUi } from 'D:/cache/code_agent/workspace/te/ui/src/stores/ui'

const SEP_OPS = '\x1e'
const SEP_F = '\x1f'
let ops = []
let nodeId = 0
const HANDLERS = new Map() // id → { key: fn }

const fmt = (v) => {
  if (typeof v === 'function' || v == null) return '-'
  return String(v)
}

const nodeOps = {
  createElement(tag) {
    const id = ++nodeId
    // 最小 DOM 表面（组件源码零改动的前提）：模板 ref 拿到的元素对象需具备
    // DOM 互操作方法——focus 为无操作（QuickJS 侧无焦点栈，控件层第一批不做
    // 焦点管理），add/removeEventListener 同为空壳（on* 属性已走 patchProp）。
    const el = {
      __id: id,
      __tag: tag,
      __children: [],
      __parent: null,
      focus() {},
      addEventListener() {},
      removeEventListener() {},
    }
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

// 控件层适配：DOM Transition（依赖 transitionend/style 计算）退化为直通——
// v-if 切换语义保留、过渡动画类名忽略（控件层第一批不实现动画）。
// app.component 注册覆盖内置同名组件（配合 build-ui.cjs
// isBuiltInComponent:()=>false 让 isProd 编译也走注册表）。
// name/mode 声明为 props 消除「不可继承属性传给 fragment 根」告警；
// 后续组件用到更多 Transition 属性（appear/duration/class*）时在此补齐。
const NoopTransition = {
  props: ['name', 'mode'],
  setup(props, { slots }) {
    return () => (slots.default ? slots.default() : null)
  },
}

// —— 组件注册表（每批适配新增；name 与 Rust 侧 --shot-ui 场景表镜像）——
const COMPONENTS = { AboutDialog, FileIcon, MessageBox, RecoveryBanner }

let app = null
let componentName = ''
let lastError = ''
let lastWarn = ''
let sceneProps = reactive({}) // mount(name, propsJson) 的响应式 props（setProps 换值触发重渲染）
let sceneDiag = () => ({}) // 场景自定诊断（AboutDialog 反显 releaseBusy/aboutOpen 等）
const container = { __id: 1, __tag: 'ROOT', __children: [], __parent: null }

/** 场景动作种子：适配期工装预置（真实集成由宿主桥回包驱动 store 写入） */
function seedScene(name) {
  if (name === 'RecoveryBanner') {
    // 崩溃恢复横幅的显示依据 = documents.recoveryCandidates（宿主
    // recoveryCandidates 回包写入；此处预置 3 条模拟启动期检出备份）
    useDocuments().recoveryCandidates = [
      'D:/work/report.md.bak',
      'D:/work/main.ts.bak',
      'D:/work/notes.txt.bak',
    ]
  } else if (name === 'AboutDialog') {
    // 模拟宿主打开弹窗（App.vue 的 `<AboutDialog v-if="ui.aboutOpen">` 同等待语义；
    // 组件 close() 置 ui.aboutOpen=false，场景断言可观察）
    const ui = useUi()
    ui.aboutOpen = true
    sceneDiag = () => ({
      releaseBusy: memState.releaseBusy,
      aboutOpen: ui.aboutOpen,
      memLoaded: memState.current !== null,
      memError: memState.current ? memState.current.error : null,
    })
  } else if (name === 'FileIcon') {
    sceneDiag = () => ({})
  }
}

/** 模拟宿主 memInfo 回包（App.vue 桥分发写 memState；此处直接写快照） */
function memSnapshot(hostWS, hostPriv, webWS, webPriv, webProcCount) {
  return { hostWS, hostPriv, webWS, webPriv, webProcCount, error: null }
}

const VLINE = {
  mount(name, propsJson) {
    componentName = name || 'MessageBox'
    const Component = COMPONENTS[componentName]
    if (!Component) throw new Error('VLINE.mount: 未知组件 ' + componentName)
    sceneProps = reactive(parseProps(propsJson))
    // 根包一层「props 转发器」：换 props（setProps）→ 重渲染走真实响应式路径
    const Root = {
      render: () => h(Component, { ...sceneProps }),
    }
    app = renderer.createApp(Root)
    app.component('Transition', NoopTransition)
    // 渲染期错误收集（QuickJS 无 stderr 观感，经 diag 暴露给 Rust 冒烟断言）
    app.config.errorHandler = (e) => {
      lastError = String((e && e.stack) || e)
    }
    app.config.warnHandler = (m) => {
      lastWarn = String(m)
    }
    // pinia 必须 install 后才能 useStore（app.use 内 setActivePinia）
    app.use(createPinia())
    sceneDiag = () => ({})
    seedScene(componentName)
    ops.push(`c${SEP_F}1${SEP_F}ROOT`)
    nodeId = 1 // ROOT 占 id=1（血训：不设会让 Vue createElement 复用 id=1 覆盖 ROOT）
    app.mount(container)
    return ops.join(SEP_OPS) // 首帧（Rust 侧随后 take 消费）
  },
  // 打开一个 danger 确认弹窗（isConfirm 双按钮 + 缺省标题「警告」）
  openConfirm() {
    confirmBox('确定要删除所选文件吗？', { danger: true })
  },
  // 打开弹窗 + nextTick flush（诊断探针：返回 Promise<ops>，node 侧 await 验证
  // flush 时机；QuickJS 宿主经 drain_jobs 泵微任务后 take 等价）
  openAndFlush() {
    confirmBox('确定要删除所选文件吗？', { danger: true })
    return nextTick().then(() => ops.join(SEP_OPS))
  },
  // 换 props（响应式）：只传要改的键（setProps({name:'README'})）
  setProps(json) {
    Object.assign(sceneProps, JSON.parse(json))
  },
  // 模拟宿主 memInfo 回包（快照 1：123456789B → 117.7 MB 等）
  memTick() {
    memState.current = memSnapshot(123456789, 234567890, 345678901, 456789012, 3)
  },
  // 模拟宿主 memReleaseResult 回包（在途标记复位 + 新快照）
  memReleaseDone() {
    memState.releaseBusy = false
    memState.current = memSnapshot(98765432, 198765432, 298765432, 398765432, 2)
  },
  // 状态诊断（冒烟断言/Rust 侧对账用）：组件名 + 弹窗状态 + 计时器 + 渲染期错误
  diag() {
    return JSON.stringify({
      component: componentName,
      open: msgState.current !== null,
      title: msgState.current ? (msgState.current.title || '') : '',
      message: msgState.current ? msgState.current.message : '',
      timers: globalThis.__vlineTimers,
      scene: sceneDiag(),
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
      // 合成事件：Vue 修饰符（.self/.prevent/.stop）依赖 ev.target/stopPropagation
      // ——无参调用会因 ev.target 访问抛 TypeError 而静默失效（冒烟实证：overlay
      // @mousedown.self 曾 tap 后零效果）。target===currentTarget 使 .self 通过。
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
      // 单 handler 失败不阻断其余（对应 Rust 侧单插件失败隔离语义）；
      // 错误进 diag（error 字段），冒烟断言对账可见而非静默吞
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

/** mount props 解析：空串/undefined → {}（组件无 props 场景直接缺省） */
function parseProps(json) {
  if (json === undefined || json === null || json === '') return {}
  try {
    return JSON.parse(json)
  } catch (e) {
    throw new Error('VLINE.mount: props 非法 JSON ' + String(json))
  }
}

globalThis.VLINE = VLINE