// V 线控件工具包入口（E5 议题 2.3）：Vue3 createRenderer → 结构化 ops。
//
// ops 协议（与 crates/crabpad-runtime/src/vline/tree.rs 严格镜像）：
//   \x1e 分隔 op，\x1f 分隔字段；第一字段为操作码：
//   c  <id> <tag>       createElement
//   t  <id> <text>      createText
//   m  <id>             createComment
//   s  <id> <text>      setElementText / setText
//   i  <child> <parent> <anchor|->
//   r  <id>             remove
//   p  <id> <key> <val|->
//   y  <id> <key> <val>  styleProp（patchProp 的 style 对象逐键展开）
//
// id 由 JS 侧自增（container=1 起），Rust 用同一 id 空间做 arena 下标 + 事件回流。
//
// 第十五批 B：本入口不再内联 nodeOps/patchProp——改用 ops-core.js（= renderer-ops.js
// 的完整 RendererOptions）。旧内联版缺 setScopeId/cloneNode/insertStaticContent，
// 且 `q`（程序性聚焦）op 与 style 移除通道也没有；本档组件是手写 h()、用不到那些，
// 但机制层只留一份才不会再腐烂。

import { createRenderer, h, ref, computed } from 'vue'
import { createShell, createTap } from '../../../packages/crabpad-sdk/vue-native/runtime/ops-core.js'

const shell = createShell()
const renderer = createRenderer({ patchProp: shell.patchProp, ...shell.nodeOps })

// —— 演示组件：计数器（首帧 + 点击回流自证）——
const Counter = {
  setup() {
    const count = ref(0)
    const doubled = computed(() => count.value * 2)
    const inc = () => {
      count.value++
    }
    return { count, doubled, inc }
  },
  render() {
    const { count, doubled, inc } = this
    return h(
      'panel',
      {
        style: {
          width: '100%',
          height: '100%',
          background: '#101628',
          padding: '24px',
          flexDirection: 'column',
          justifyContent: 'center',
          alignItems: 'center',
          gap: '12px',
        },
      },
      [
        h('label', { style: { color: '#e8eaf2', fontSize: '22px' } },
          `计数 ${count} ×2 = ${doubled}`),
        h('button', {
          style: {
            background: '#3b82f6',
            color: '#ffffff',
            padding: '10px 28px',
            fontSize: '18px',
          },
          onClick: inc,
        }, '+1'),
        // 图像通道自证（第十一批）：真实 PNG 字节内联为 data URL，**只声明宽 48px**，
        // 高由解码出来的内禀比例（1×1 → 48px）补齐 —— 一次覆盖 src 解析、解码请求、
        // 内禀补全、图集装箱、GPU 采样五环。目检见 --vline 窗口与 --shot-vline 出图。
        h('img', {
          src: 'data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP4z8DwHwAFAAH/VscvDQAAAABJRU5ErkJggg==',
          style: { width: '48px' },
        }),
        h('label', { style: { color: '#7b93a0', fontSize: '13px' } },
          'Vue3 + QuickJS + Taffy + wgpu'),
      ]
    )
  },
}

const app = renderer.createApp(Counter)

const VLINE = {
  mount() {
    // ROOT 恒占 id=1（ops-core makeRoot 内已把自增计数器归零）
    app.mount(shell.makeRoot('ROOT'))
    return shell.join() // 首帧（宿主丢弃返回值、随后 take 消费同一队列）
  },
  imageState: shell.imageState,
  transitionEvent: shell.transitionEvent,
  animationEvent: shell.animationEvent,
  tap: createTap(shell),
  take: () => shell.take(),
  unmount() {
    app.unmount()
    return shell.join()
  },
}

globalThis.VLINE = VLINE