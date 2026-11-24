// Test-only author page shared by Node and the real QuickJS host. The message
// implementation, renderer, scheduler and lifecycle hooks are production code.
import { installPreviewTimers } from '../../../ui/native/components/host-shims.js'
import { createRenderer, defineComponent, h, nextTick, onBeforeUnmount, ref } from 'vue'
import { NMessageProvider, useMessage } from 'naive-ui/es/message'
import { AppConfigProvider, AppMessageProvider, useAppMessage, appDarkTheme } from '../../../ui/src/index.ts'
import { createShell, createTap } from '../../../ui/native/components/ops-core.js'

const shell = createShell()
const timers = installPreviewTimers(shell.onError)
const events = []
const refs = new Map()
const options = globalThis.__messageOptions || {}
const Content = defineComponent({
  props: ['label'],
  setup(props) {
    onBeforeUnmount(() => events.push('unmounted:' + props.label))
    return () => h('span', { class: 'message-test-content' }, props.label)
  },
})
const Author = defineComponent({
  setup() {
    const message = useAppMessage()
    let sequence = 0
    const show = (label, duration, type = 'info') => {
      refs.set(label, message[type](() => h(Content, { label }), {
        duration,
        closable: options.closable ?? true,
        keepAliveOnHover: options.keepAliveOnHover,
        showIcon: options.showIcon,
        onClose: () => {
          events.push('closed:' + label)
          if (options.failClose === 'async') return Promise.reject(new Error('message-close-async-fault'))
          if (options.failClose) throw new Error('message-close-fault')
          return false
        },
        onAfterLeave: () => events.push('left:' + label),
      }))
    }
    return () => h('section', { class: 'message-test-actions' }, [
      h('button', { class: 'message-test-first', onClick: () => show('first', 100) }, 'First'),
      h('button', { class: 'message-test-second', onClick: () => show('second', 250) }, 'Second'),
      h('button', { class: 'message-test-close-first', onClick: () => refs.get('first')?.destroy() }, 'Close first'),
      h('button', { class: 'message-test-default', onClick: () => show('default', undefined, 'create') }, 'Default duration'),
      h('button', { class: 'message-test-persistent', onClick: () => show('persistent', 0) }, 'Persistent'),
      ...['create', 'info', 'success', 'warning', 'error', 'loading'].map(type => h('button', {
        class: 'message-test-type-' + type, onClick: () => show(type, 0, type),
      }, type)),
      h('button', { class: 'message-test-next', onClick: () => show('item' + ++sequence, 0) }, 'Next'),
      h('button', { class: 'message-test-update', onClick: () => {
        const current = refs.get('persistent')
        current.content = () => h(Content, { label: 'updated' })
        current.type = 'success'
        current.closable = false
      } }, 'Update'),
      h('button', { class: 'message-test-close-all', onClick: () => message.destroyAll() }, 'Close all'),
    ])
  },
})
let provider = null
const Root = defineComponent({
  setup() {
    const visible = ref(true)
    return () => h(AppConfigProvider, { abstract: true, theme: options.dark ? appDarkTheme : null }, { default: () => h('main', { class: ['message-test-page', options.dark ? 'message-test-dark' : ''] }, [
      h('button', { class: 'message-test-toggle', onClick: () => { visible.value = !visible.value } }, 'Toggle provider'),
      // 60s：判据只要求「无关定时器在 Provider 卸载/重挂载期间仍存活」，
      // 不要求它在测试窗口内触发。10s 曾在完整套件并行负载下被真实墙钟
      // 耗尽，把 :103 的 pending==1 变成 0（verify 2026-11-12 红样留档）。
      h('button', { class: 'message-test-outsider', onClick: () => setTimeout(() => events.push('outsider'), 60000) }, 'Other owner'),
      visible.value ? h(AppMessageProvider, {
        ref: value => { provider = value }, duration: options.duration,
        placement: options.placement || 'top', max: options.max, keepAliveOnHover: options.keepAliveOnHover,
      }, { default: () => h(Author) }) : null,
    ]) })
  },
})
const renderer = createRenderer({ patchProp: shell.patchProp, ...shell.nodeOps })
const app = renderer.createApp(Root)
app.config.errorHandler = shell.onError
app.config.warnHandler = shell.onWarn
const root = shell.makeRoot('body')
app.mount(root)
export { shell, timers, events, root, nextTick }
export const exportsReady = { provider: AppMessageProvider === NMessageProvider, api: useAppMessage === useMessage }
export const tap = createTap(shell)
export const providerState = () => provider ? {
  messages: provider.messageList.length,
  refs: Object.keys(provider.messageRefs).length,
} : null
export const stop = () => { try { app.unmount() } finally { timers.dispose() } }

function findClass(node, name) {
  const result = []
  if (String(node.__className || '').split(/\s+/).includes(name)) result.push(node)
  for (const child of node.__children || []) result.push(...findClass(child, name))
  return result
}
function text(node) {
  if (node.nodeType === 8) return ''
  if (node.nodeType === 3) return node.__text || ''
  return (node.textContent || '') + (node.__children || []).map(text).join('')
}

// Fixture-only observation and ordinary button input, not a production API or
// hidden setter on the author page. VlineHost drains real QuickJS jobs afterward.
globalThis.VLINE = {
  tap,
  transitionEvent: shell.transitionEvent,
  click(name) {
    const matches = findClass(root, name)
    if (matches.length !== 1) throw new Error('Expected one button: ' + name)
    tap(matches[0].__id, '{"type":"click","x":12,"y":12}')
  },
  pumpTimers: () => timers.pump(),
  timerWaitMs: () => String(timers.waitMs()),
  setRects(json) {
    const data = JSON.parse(json)
    for (const [id, rect] of Object.entries(data.rects || {})) {
      const el = shell.byId.get(Number(id))
      if (el) el.__rect = rect
    }
    for (const [id, size] of Object.entries(data.sizes || {})) shell.byId.get(Number(id))?.__setLayoutSize(size)
    for (const [id, frame] of Object.entries(data.frames || {})) shell.byId.get(Number(id))?.__setNativeFrame(frame)
    return shell.join()
  },
  take: () => shell.take(),
  unmount: () => { stop(); return shell.join() },
  snapshot: () => JSON.stringify({
    contents: findClass(root, 'message-test-content').map(text),
    containers: findClass(root, 'n-message-container').length,
    provider: providerState(),
    timers: timers.stats(), events,
    error: shell.errs.error, warn: shell.errs.warn,
  }),
}
