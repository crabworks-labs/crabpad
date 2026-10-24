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
// ops 协议与 vline.js 完全同构（\x1e 分隔 op / \x1f 分隔字段）。

// 第十五批 B：nodeOps / patchProp / tap / take 全部交给 ops-core.js（本档曾内联
// 一份缺 setScopeId/cloneNode/insertStaticContent 的旧渲染器，见 renderer-ops.js 头）。

import '../components/host-shims.js'
import { createRenderer, nextTick, h, reactive } from 'vue'
import { createPinia } from 'pinia'
import { createShell, createTap } from '../components/ops-core.js'
import AboutDialog from 'D:/cache/code_agent/workspace/te/ui/src/components/AboutDialog.vue'
import FileIcon from 'D:/cache/code_agent/workspace/te/ui/src/components/FileIcon.vue'
import MessageBox from 'D:/cache/code_agent/workspace/te/ui/src/components/MessageBox.vue'
import RecoveryBanner from 'D:/cache/code_agent/workspace/te/ui/src/components/RecoveryBanner.vue'
import { memState } from 'D:/cache/code_agent/workspace/te/ui/src/aboutMem'
import { msgState, confirmBox } from 'D:/cache/code_agent/workspace/te/ui/src/msgbox'
import { useDocuments } from 'D:/cache/code_agent/workspace/te/ui/src/stores/documents'
import { useUi } from 'D:/cache/code_agent/workspace/te/ui/src/stores/ui'

const shell = createShell()

const renderer = createRenderer({ patchProp: shell.patchProp, ...shell.nodeOps })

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
let sceneProps = reactive({}) // mount(name, propsJson) 的响应式 props（setProps 换值触发重渲染）
let sceneDiag = () => ({}) // 场景自定诊断（AboutDialog 反显 releaseBusy/aboutOpen 等）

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
    app.config.errorHandler = shell.onError
    app.config.warnHandler = shell.onWarn
    // pinia 必须 install 后才能 useStore（app.use 内 setActivePinia）
    app.use(createPinia())
    sceneDiag = () => ({})
    seedScene(componentName)
    app.mount(shell.makeRoot('ROOT')) // ROOT 恒占 id=1（ops-core 内已归零计数器）
    return shell.join() // 首帧（Rust 侧随后 take 消费）
  },
  // 打开一个 danger 确认弹窗（isConfirm 双按钮 + 缺省标题「警告」）
  openConfirm() {
    confirmBox('确定要删除所选文件吗？', { danger: true })
  },
  // 打开弹窗 + nextTick flush（诊断探针：返回 Promise<ops>，node 侧 await 验证
  // flush 时机；QuickJS 宿主经 drain_jobs 泵微任务后 take 等价）
  openAndFlush() {
    confirmBox('确定要删除所选文件吗？', { danger: true })
    return nextTick().then(() => shell.join())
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
      error: shell.errs.error,
      warn: shell.errs.warn,
    })
  },
  // 热修 §13 定稿语义（按类型派发 + 带坐标 + target=命中元素），见 ops-core.js
  tap: createTap(shell),
  take: () => shell.take(),
  unmount() {
    app.unmount()
    return shell.join()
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