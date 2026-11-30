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
//   VLINE.tap(id)/setRects(json)/take()/diag()/unmount()
//
// 根组件 = 薄包装（render 返回 h(Component, {...sceneProps})）：props 经响应式
// 对象注入——场景可用 setProps() 换 props 触发重渲染（FileIcon 换扩展名等）。
// 包装渲染只有 1 个 vnode，不引入额外节点层。
//
// ops 协议与 vline.js 完全同构（\x1e 分隔 op / \x1f 分隔字段）。

// 第十五批 B：nodeOps / patchProp / tap / take 全部交给 ops-core.js（本档曾内联
// 一份缺 setScopeId/cloneNode/insertStaticContent 的旧渲染器，见 renderer-ops.js 头）。

import { installPreviewTimers } from '../../../packages/crabpad-sdk/vue-native/runtime/host-shims.js'
import { createRenderer, nextTick, h, reactive, Transition, TransitionGroup } from 'vue'
import { createPinia } from 'pinia'
import { createShell, createTap } from '../../../packages/crabpad-sdk/vue-native/runtime/ops-core.js'
import AboutDialog from '../../src/components/AboutDialog.vue'
import FileIcon from '../../src/components/FileIcon.vue'
import MessageBox from '../../src/components/MessageBox.vue'
import RecoveryBanner from '../../src/components/RecoveryBanner.vue'
import ScaffoldApp from '../../src/scaffold/App.vue'
import LayoutFixture from '../../src/scaffold/LayoutFixture.vue'
import { memState } from '../../src/aboutMem'
import { msgState, confirmBox } from '../../src/msgbox'
import { useDocuments } from '../../src/stores/documents'
import { useUi } from '../../src/stores/ui'
import {
  AppConfigProvider as NaiveConfigProvider,
  AppSelect as NaiveNSelect,
  appDarkTheme,
} from '../../src/components/native'

const shell = createShell()
const timers = installPreviewTimers(shell.onError)

const renderer = createRenderer({ patchProp: shell.patchProp, ...shell.nodeOps })

// —— 组件注册表（每批适配新增；name 与 Rust 侧 --shot-ui 场景表镜像）——
// NaiveSelect = naive 下拉（2026-10-31 AppSelect 迁 NSelect 后的 parity 基准场景；
// 与 packages/crabpad-sdk/crabpad/reference/webref/entries/harness.js 的同名包装逐字节同构——dark 主题 Provider +
// 固定 options，webref 对照按「选中标签亮字带 + 几何 parity」双侧断言）。
const NaiveSelect = {
  render() {
    return h(NaiveConfigProvider, { theme: appDarkTheme }, {
      default: () =>
        h('div', { style: 'padding:60px' }, [
          h(NaiveNSelect, {
            value: 'consolas',
            options: [
              { label: 'Cascadia Mono', value: 'cascadia' },
              { label: 'Consolas', value: 'consolas' },
              { label: '微软雅黑', value: 'yahei' },
            ],
            style: 'width:260px',
          }),
        ]),
    })
  },
}
const COMPONENTS = { AboutDialog, FileIcon, MessageBox, RecoveryBanner, NaiveSelect, ScaffoldApp, LayoutFixture }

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
  // 布局验收私有读回：只读构建器封在实际组件上的源码指纹，不从磁盘/请求补值。
  __layoutSourceHash() {
    const hash = LayoutFixture.__crabpadLayoutSourceHash
    if (typeof hash !== 'string' || !/^[a-f0-9]{64}$/.test(hash)) {
      throw new Error('layout fixture source seal missing or invalid')
    }
    return hash
  },
  mount(name, propsJson) {
    componentName = name || 'MessageBox'
    const Component = COMPONENTS[componentName]
    if (!Component) throw new Error('VLINE.mount: 未知组件 ' + componentName)
    sceneProps = reactive(parseProps(propsJson))
    // 根包一层「props 转发器」：换 props（setProps）→ 重渲染走真实响应式路径
    const Root = {
      render: () => componentName === 'AboutDialog'
        ? h(NaiveConfigProvider, { abstract: true, theme: appDarkTheme }, { default: () => h(Component, { ...sceneProps }) })
        : h(Component, { ...sceneProps }),
    }
    app = renderer.createApp(Root)
    app.component('Transition', Transition)
    app.component('TransitionGroup', TransitionGroup)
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
  // 布局回传（逻辑 CSS px）：整帧落定后按位置/视口/内容尺寸分别通知。
  // join 不清空 ops；Rust 随后的 sync/take 仍须消费本轮回调产生的变更。
  setRects(json) {
    let data = {}
    try {
      data = JSON.parse(String(json || '{}')) || {}
    } catch (e) {
      shell.errs.error = String(e)
    }
    shell.setRects(data)
    return shell.join()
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
      timerRuntime: timers.stats(),
      scene: sceneDiag(),
      error: shell.errs.error,
      warn: shell.errs.warn,
    })
  },
  // 热修 §13 定稿语义（按类型派发 + 带坐标 + target=命中元素），见 ops-core.js
  imageState: shell.imageState,
  transitionEvent: shell.transitionEvent,
  animationEvent: shell.animationEvent,
  tap: createTap(shell),
  take: () => shell.take(),
  pumpTimers: () => timers.pump(),
  timerWaitMs: () => String(timers.waitMs()),
  unmount() {
    try { app.unmount() } finally { timers.dispose() }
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