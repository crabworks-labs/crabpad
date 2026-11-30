// web 孪生场景 harness（2026-10-31 跨引擎保真对照）：与 ui/native/entries/ui.js 的
// 组件适配工装逐点镜像——同组件、同 props、同动作序列、同 NoopTransition 语义——
// 但跑在**真浏览器**（Edge headless，runtime-dom + 真 DOM + naive cssr 运行时样式）
// 上，作为「web 端」参照像。对照工具 packages/crabpad-sdk/crabpad/reference/check-webref.cjs 对两侧截图施加同一
// 不变量集，两侧都过 = native-ui 展示与 web 端一致。
//
// 与 native 侧的三处**场景契约**差异（都是 harness 语义，不是产品语义）：
//   ① native frame_vline 硬编码 ThemeKind::Dark（src/main.rs frame_vline）⇒
//      这里显式 dataset.theme='dark'（styles.css 的 :root[data-theme='dark'] 变量块）
//   ② native 场景清屏色 #101617（Renderer::set_clear）⇒ html 模板 body 背景同色
//   ③ native 无动画（NoopTransition）；浏览器 Transition 会引入 enter/leave 动画类，
//      为终态对齐同样注册 NoopTransition（v-if 语义保留）
//
// 桥命令：ui/src/bridge/client 对 window.chrome.webview 走可选链短路，浏览器里
// 静默丢弃——与 QuickJS 场景档同一语义，无需额外桩。

import { createApp, h, reactive, nextTick } from 'vue'
import { createPinia } from 'pinia'
import AboutDialog from '../../../../../../ui/src/components/AboutDialog.vue'
import FileIcon from '../../../../../../ui/src/components/FileIcon.vue'
import MessageBox from '../../../../../../ui/src/components/MessageBox.vue'
import RecoveryBanner from '../../../../../../ui/src/components/RecoveryBanner.vue'
import { memState } from '../../../../../../ui/src/aboutMem'
import { confirmBox } from '../../../../../../ui/src/msgbox'
import { useDocuments } from '../../../../../../ui/src/stores/documents'
import {
  AppConfigProvider as NaiveConfigProvider,
  AppSelect as NaiveNSelect,
  appDarkTheme,
} from '../../../../../../ui/src/components/native'
import '../../../../../../ui/src/styles.css'

// naive 下拉 parity 基准（与 ui/native/entries/ui.js 的 NaiveSelect 逐字节同构）：
// dark 主题 Provider + 固定 options——webref 对照按「选中标签亮字带 + 几何
// parity」双侧断言。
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

const COMPONENTS = {
  mbox: MessageBox,
  banner: RecoveryBanner,
  about: AboutDialog,
  fileicon: FileIcon,
  select: NaiveSelect,
}

/** 与 ui/native/entries/ui.js 同一定义：v-if 语义保留、动画类名忽略 */
const NoopTransition = {
  props: ['name', 'mode'],
  setup(props, { slots }) {
    return () => (slots.default ? slots.default() : null)
  },
}

/** 模拟宿主 memInfo 回包（ui.js memSnapshot 同构） */
function memSnapshot(hostWS, hostPriv, webWS, webPriv, webProcCount) {
  return { hostWS, hostPriv, webWS, webPriv, webProcCount, error: null }
}

/**
 * 跑一个场景帧：mount + 按帧号执行动作 + settle。
 * @param scene 'mbox'|'banner'|'about'|'fileicon'
 * @param frame 帧号（与 Rust scene_* 的帧语义一致；只实现对照表里用到的帧）
 */
/** 正常阶段只留可读状态，不往参照画面加像素；失败横幅必须持续可见。 */
function stage(text, bg) {
  window.__webrefStage = text
  const errors = window.__webrefErrors
  if (!Array.isArray(errors) || errors.length === 0) return
  text = errors.join('\n')
  bg = '#ff5050'
  let el = document.getElementById('__webref_stage')
  if (!el) {
    el = document.createElement('div')
    el.id = '__webref_stage'
    el.style.cssText =
      'position:fixed;left:0;right:0;bottom:0;z-index:99998;font:12px monospace;' +
      'padding:3px 8px;color:#7ba05a;background:#1c1c1e;white-space:pre;' +
      'max-height:40%;overflow:hidden'
    document.documentElement.appendChild(el)
  }
  el.style.background = bg || '#1c1c1e'
  el.textContent = text
}

export async function runScene(scene, frame) {
  stage(`S1 eval ${scene}#${frame}`, '#88ff88')
  document.documentElement.dataset.theme = 'dark' // 场景契约①
  const Component = COMPONENTS[scene]
  if (!Component) throw new Error('runScene: 未知场景 ' + scene)
  // 响应式 props 转发根（fileicon 帧 1 走 setProps 路径换扩展名，同 ui.js）
  const props = reactive(sceneProps(scene, frame))
  const Root = {
    render: () => scene === 'about'
      ? h(NaiveConfigProvider, { abstract: true, theme: appDarkTheme }, { default: () => h(Component, props) })
      : h(Component, props),
  }
  const app = createApp(Root)
  app.component('Transition', NoopTransition)
  app.use(createPinia())
  // Vue 生产构建把渲染期错误经 errorHandler 吞进 console——headless 里 console
  // 无人听，必须把它画进画面（否则「挂载成功 + 渲染零输出」无从归因）
  app.config.errorHandler = (err, _i, info) => {
    const message = `RENDER-ERROR ${info}\n${(err && err.stack) || err}`
    window.__webrefFail(message)
    stage(message, '#ff5050')
  }
  app.config.warnHandler = (msg) => {
    window.__webrefFail(`RENDER-WARN ${msg}`)
    stage(`RENDER-WARN ${msg}`, '#ffb060')
  }

  // 场景种子（ui.js seedScene 同构；必须先于 mount）
  if (scene === 'banner') {
    useDocuments().recoveryCandidates = [
      'D:/work/report.md.bak',
      'D:/work/main.ts.bak',
      'D:/work/notes.txt.bak',
    ]
  }

  stage('S2 mount', '#88ddff')
  app.mount(document.getElementById('app'))
  stage('S3 mounted', '#ffff88')

  if (scene === 'mbox' && frame >= 1) {
    confirmBox('确定要删除所选文件吗？', { danger: true })
  } else if (scene === 'about') {
    if (frame >= 1) {
      const buttons = Array.from(document.querySelectorAll('button')).filter(button => button.textContent.trim() === '释放内存')
      if (buttons.length !== 1) throw new Error(`about release action missing/ambiguous: ${buttons.length}`)
      buttons[0].click()
      await nextTick()
    }
    if (frame >= 2) memState.current = memSnapshot(123456789, 234567890, 345678901, 456789012, 3)
  } else if (scene === 'fileicon' && frame >= 1) {
    Object.assign(props, { name: 'README' })
  }

  await nextTick()
  await nextTick()
  const rootEl = document.getElementById('app')
  stage(`S4 ${scene}#${frame} appHTML[${(rootEl.innerHTML || '').length}]`)
  if (window.__webrefErrors.length === 0) document.title = `webref ${scene}#${frame}`
}

/** 场景 mount props（与 Rust scene_* 的 props_json 一致） */
function sceneProps(scene, frame) {
  if (scene === 'fileicon') return { name: frame >= 1 ? 'README' : 'main.ts', size: 16 }
  return {}
}
