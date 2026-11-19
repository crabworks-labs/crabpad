import test from 'node:test'
import assert from 'node:assert/strict'
import { build } from 'esbuild'
import { createRequire } from 'node:module'
import { dirname, join } from 'node:path'
import { fileURLToPath } from 'node:url'
import { runInNewContext } from 'node:vm'

const require = createRequire(import.meta.url)
const { NATIVE_VUE, CSSR_NATIVE, naiveEsmPlugin, nativeVuePlugin } = require('../../tools/lib/ui-build-plugins.cjs')
const uiRoot = join(dirname(fileURLToPath(import.meta.url)), '..')
const built = await build({
  stdin: { resolveDir: uiRoot, contents: `
    import * as sdk from './src/components/native/index.ts'
    import { NNotificationProvider, useNotification } from 'naive-ui/es/notification'
    import { createRenderer, defineComponent, h, nextTick, onBeforeUnmount, ref } from 'vue'
    import { createShell, createTap } from './native/components/ops-core.js'
    import { installPreviewTimers } from './native/components/host-shims.js'
    export const exportsReady = {
      provider: sdk.AppNotificationProvider === NNotificationProvider,
      api: sdk.useAppNotification === useNotification,
    }
    export const shell = createShell(), timers = installPreviewTimers(shell.onError), events = []
    export const root = shell.makeRoot('body'), tap = createTap(shell)
    export { nextTick }
    let provider, app, sequence = 0
    const handles = new Map()
    const Content = defineComponent({ props: ['label'], setup(props) {
      onBeforeUnmount(() => events.push('unmounted:' + props.label))
      return () => h('span', { class: 'notification-test-content' }, props.label)
    } })
    const Author = defineComponent({ setup() {
      const notification = sdk.useAppNotification(), canClose = ref(false)
      const show = (label, duration, type = 'info') => {
        const options = { title: 'Title ' + label, description: 'Description ' + label,
          content: () => h(Content, { label }), meta: 'Meta ' + label,
          action: () => h('button', { class: 'notification-test-action-' + label,
            onClick: () => events.push('action:' + label) }, 'Action'),
          duration, onClose: () => globalThis.__notificationOptions?.failClose
            ? Promise.reject(new Error('notification-close-fault')) : canClose.value,
          onAfterEnter: () => events.push('entered:' + label),
          onAfterLeave: () => {
            events.push('left:' + label)
            if (globalThis.__notificationOptions?.failAfterLeave) throw new Error('notification-after-leave-fault')
          },
        }
        const handle = notification[type](options)
        handles.set(label, handle)
      }
      return () => h('section', [
        h('button', { class: 'notification-test-first', onClick: () => show('first', 100) }, 'First'),
        h('button', { class: 'notification-test-second', onClick: () => show('second', 250) }, 'Second'),
        h('button', { class: 'notification-test-persistent', onClick: () => show('persistent', 0) }, 'Persistent'),
        h('button', { class: 'notification-test-default', onClick: () => show('default', undefined) }, 'Default'),
        ...['info', 'success', 'warning', 'error'].map(type => h('button', {
          class: 'notification-test-type-' + type, onClick: () => show(type, 0, type),
        }, type)),
        h('button', { class: 'notification-test-next', onClick: () => show('item' + ++sequence, 0) }, 'Next'),
        h('button', { class: 'notification-test-update', onClick: () => {
          const current = handles.get('first')
          current.title = 'Updated title'
          current.content = () => h(Content, { label: 'updated' })
        } }, 'Update'),
        h('button', { class: 'notification-test-close-first', onClick: () => handles.get('first')?.destroy() }, 'Close first'),
        h('button', { class: 'notification-test-close-all', onClick: () => notification.destroyAll() }, 'Close all'),
        h('button', { class: 'notification-test-allow-close', onClick: () => { canClose.value = true } }, 'Allow close'),
      ])
    } })
    const Root = defineComponent({ setup() {
      const visible = ref(true)
      return () => h(sdk.AppConfigProvider, { abstract: true, theme: sdk.appDarkTheme }, { default: () => h('main', [
        h('button', { class: 'notification-test-provider', onClick: () => { visible.value = !visible.value } }, 'Provider'),
        h('button', { class: 'notification-test-outsider', onClick: () => setTimeout(() => events.push('outsider'), 10000) }, 'Other owner'),
        visible.value ? h(sdk.AppNotificationProvider, { scrollable: false, keepAliveOnHover: true,
          placement: globalThis.__notificationOptions?.placement || 'top-right',
          max: globalThis.__notificationOptions?.max, ref: value => { provider = value },
        }, { default: () => h(Author) }) : null,
      ]) })
    } })
    export const start = () => {
      app = createRenderer({ patchProp: shell.patchProp, ...shell.nodeOps }).createApp(Root)
      app.config.errorHandler = shell.onError
      app.config.warnHandler = shell.onWarn
      app.mount(root)
    }
    export const providerState = () => provider ? {
      records: provider.notificationList.length, refs: Object.keys(provider.notificationRefs).length,
    } : null
    export const stop = () => { try { app?.unmount() } finally { timers.dispose() } }
  ` },
  bundle: true, write: false, format: 'cjs', platform: 'neutral', minify: true, target: 'es2020',
  conditions: ['require', 'default'], mainFields: ['module', 'main'],
  define: { 'process.env.NODE_ENV': '"production"', __VUE_OPTIONS_API__: 'true', __VUE_PROD_DEVTOOLS__: 'false' },
  alias: { vue: NATIVE_VUE, '@css-render/vue3-ssr': CSSR_NATIVE }, nodePaths: [join(uiRoot, 'node_modules')],
  plugins: [naiveEsmPlugin, nativeVuePlugin], logLevel: 'silent', metafile: true,
})
assert.equal(Object.keys(built.metafile.inputs).some(file => /@vue[\\/]runtime-dom/.test(file)), false)

function nodes(root, className) {
  const result = []
  const visit = node => {
    if (String(node.__className || '').split(/\s+/).includes(className)) result.push(node)
    for (const child of node.__children || []) visit(child)
  }
  visit(root)
  return result
}
function text(node) {
  if (node.nodeType === 8) return ''
  if (node.nodeType === 3) return node.__text || ''
  return (node.textContent || '') + (node.__children || []).map(text).join('')
}

async function withNotifications(run, options = {}) {
  let now = 0
  const module = { exports: {} }
  const host = { module, exports: module.exports, __vlineNowMs: () => now, __notificationOptions: options }
  runInNewContext(built.outputFiles[0].text, host, { timeout: 10000 })
  const api = module.exports
  assert.equal(api.exportsReady.provider, true, 'AppNotificationProvider must be the real upstream provider')
  assert.equal(api.exportsReady.api, true, 'useAppNotification must preserve the upstream API')
  api.start()
  const flush = async () => { await api.nextTick(); await api.nextTick() }
  const clean = () => {
    assert.equal(api.shell.errs.error, '', 'notification error diagnostic')
    assert.equal(api.shell.errs.warn, '', 'notification warning diagnostic')
  }
  const frame = async () => {
    // Lifecycle-only confirmation: no CSS motion. GPU/timing is tested separately.
    for (const el of api.shell.byId.values()) el.__setNativeFrame?.({ transitions: [], animations: [] })
    await flush()
  }
  const phases = async () => {
    for (let i = 0; i < 2; i++) {
      now = (Math.floor(now / 16) + 1) * 16
      api.timers.pump(); await flush(); await frame()
    }
    clean()
  }
  const click = async className => {
    const matches = nodes(api.root, className)
    assert.equal(matches.length, 1, `ordinary button .${className}`)
    api.tap(matches[0].__id, '{"type":"click","x":12,"y":12}')
    await flush(); clean()
  }
  const at = async value => { now = value; api.timers.pump(); await flush(); clean() }
  const contents = () => nodes(api.root, 'notification-test-content').map(text)
  const empty = () => {
    assert.deepEqual(contents(), [])
    assert.equal(nodes(api.root, 'n-notification-container').length, 0, 'empty container is removed')
    const state = api.providerState()
    if (state) { assert.equal(state.records, 0); assert.equal(state.refs, 0) }
  }
  try {
    await flush(); clean()
    await run({ ...api, host, flush, frame, phases, click, at, contents, empty, clean })
    await flush(); clean()
  } finally { api.stop() }
}

test('notification public exports preserve upstream component and API identity', async () => {
  await withNotifications(async ({ empty }) => empty())
})

test('notification waits for native measurement and a seeded collapsed frame before starting expansion', async () => {
  await withNotifications(async ({ click, root, flush }) => {
    await click('notification-test-persistent')
    const wrapper = nodes(root, 'n-notification-wrapper')[0]
    assert.notEqual(wrapper.style.height, '0px', 'nextTick before native layout cannot measure a zero-height notification')
    const layout = async height => {
      wrapper.__rect = [0, 0, 403, height]
      wrapper.__setLayoutSize([403, height, 403, height, 0, 0, 403, height])
      wrapper.__setNativeFrame({ transitions: [], animations: [], box: [0, 0, 403, height] })
      await flush()
    }
    await layout(154)
    assert.equal(wrapper.style.height, '154px')
    assert.equal(wrapper.style.maxHeight, '0')
    assert.equal(wrapper.style.transition, 'none', 'the collapsed starting frame must be applied without a transition')
    await layout(0)
    assert.equal(wrapper.style.maxHeight, '154px')
    assert.equal(wrapper.style.transition, '', 'only the next real layout frame can start expansion')
  })
})

test('notification leave keeps a measured starting height until the native frame acknowledges it', async () => {
  await withNotifications(async ({ click, phases, root, flush }) => {
    await click('notification-test-persistent'); await phases()
    const wrapper = nodes(root, 'n-notification-wrapper')[0]
    wrapper.__rect = [0, 0, 403, 154]
    wrapper.__setLayoutSize([403, 154, 403, 154, 0, 0, 403, 154])
    await click('notification-test-close-all')
    assert.equal(wrapper.style.height, '154px')
    assert.equal(wrapper.style.maxHeight, '154px', 'synchronous onLeave must not erase the native starting target before layout')
    wrapper.__setNativeFrame({ transitions: [], animations: [], box: [0, 0, 403, 154] })
    await flush()
    assert.equal(wrapper.style.maxHeight, '0', 'only a real seeded frame starts height collapse')
  })
})

test('notification unmount before measurement removes frame callbacks and cannot emit late styles', async () => {
  await withNotifications(async ({ click, root, flush, shell, timers, empty }) => {
    await click('notification-test-persistent')
    const wrapper = nodes(root, 'n-notification-wrapper')[0]
    assert.ok(wrapper.__nativeFrames.size >= 2, 'measurement and Transition each own a callback')
    await click('notification-test-provider'); empty()
    assert.equal(wrapper.__nativeFrames.size, 0)
    assert.equal(wrapper.hasAttribute('__nativeFrameObserver'), false)
    assert.equal(timers.stats().pending, 0)
    shell.take()
    wrapper.__rect = [0, 0, 403, 154]
    wrapper.__setNativeFrame({ transitions: [], animations: [], box: [0, 0, 403, 154] })
    await flush()
    assert.equal(shell.take(), '', 'late native geometry cannot revive an unmounted measurement')
  })
})

test('notification destroy before measurement cancels expansion rather than reviving the leaving owner', async () => {
  await withNotifications(async ({ click, root, flush, phases, empty }) => {
    await click('notification-test-persistent')
    const wrapper = nodes(root, 'n-notification-wrapper')[0]
    await click('notification-test-close-all')
    wrapper.__rect = [0, 0, 403, 154]
    wrapper.__setNativeFrame({ transitions: [], animations: [], box: [0, 0, 403, 154] })
    await flush()
    assert.equal(wrapper.style.maxHeight, '0', 'the stale enter callback cannot expand after destroy')
    await phases(); empty()
    assert.equal(wrapper.__nativeFrames.size, 0)
  })
})

test('notification title, description, meta and action update without replacing its owner', async () => {
  await withNotifications(async ({ click, phases, root, contents, events }) => {
    await click('notification-test-first'); await phases()
    const before = nodes(root, 'n-notification')[0].__id
    assert.deepEqual(contents(), ['first'])
    for (const phrase of ['Title first', 'Description first', 'Meta first']) assert.ok(text(nodes(root, 'n-notification')[0]).includes(phrase))
    await click('notification-test-action-first')
    assert.ok(events.includes('action:first'))
    await click('notification-test-update')
    assert.deepEqual(contents(), ['updated'])
    assert.equal(nodes(root, 'n-notification')[0].__id, before)
    assert.ok(text(nodes(root, 'n-notification')[0]).includes('Updated title'))
  })
})

test('notification deadlines and stacked identities remain independent through leave completion', async () => {
  await withNotifications(async ({ click, at, phases, contents, empty, timers, events }) => {
    await click('notification-test-first'); await phases()
    await at(50); await click('notification-test-second'); await phases()
    await at(99); assert.deepEqual(contents(), ['first', 'second'])
    await at(100); assert.deepEqual(contents(), ['first', 'second'], 'expiry starts leave, not immediate removal')
    await phases(); assert.deepEqual(contents(), ['second'])
    await at(299); assert.deepEqual(contents(), ['second'])
    await at(300); await phases(); empty()
    assert.equal(events.filter(event => event === 'left:first').length, 1)
    assert.equal(events.filter(event => event === 'left:second').length, 1)
    assert.equal(timers.stats().pending, 0)
  })
})

test('notification default and zero durations remain persistent until explicit close-all', async () => {
  await withNotifications(async ({ click, at, phases, contents, empty, timers }) => {
    await click('notification-test-default'); await click('notification-test-persistent'); await phases()
    await at(100000); assert.deepEqual(contents(), ['default', 'persistent'])
    assert.equal(timers.stats().pending, 0)
    await click('notification-test-close-all'); await phases(); empty()
  })
})

test('notification hover cancels its deadline and leaving restarts the documented full duration', async () => {
  await withNotifications(async ({ click, at, phases, root, tap, flush, contents, empty }) => {
    await click('notification-test-first'); await phases()
    const wrapper = nodes(root, 'n-notification-wrapper')[0]
    await at(60)
    tap(wrapper.__id, '{"type":"mouseenter","x":12,"y":12}'); await flush()
    await at(1000); assert.deepEqual(contents(), ['first'])
    tap(wrapper.__id, '{"type":"mouseleave","x":12,"y":12}'); await flush()
    await at(1099); assert.deepEqual(contents(), ['first'])
    await at(1100); await phases(); empty()
  })
})

test('notification close button respects a false callback and closes after authorization by the author', async () => {
  await withNotifications(async ({ click, phases, root, tap, flush, contents, empty }) => {
    await click('notification-test-persistent'); await phases()
    const close = nodes(root, 'n-notification__close')[0]
    assert.ok(close)
    tap(close.__id, '{"type":"click","x":12,"y":12}'); await flush()
    assert.deepEqual(contents(), ['persistent'], 'onClose=false veto must preserve the notification')
    await click('notification-test-allow-close')
    tap(close.__id, '{"type":"click","x":12,"y":12}'); await flush(); await phases(); empty()
  })
})

test('notification asynchronous close failure reaches its owning diagnostic and does not remove the notice', async () => {
  await withNotifications(async ({ click, phases, root, tap, flush, contents, shell }) => {
    await click('notification-test-persistent'); await phases()
    tap(nodes(root, 'n-notification__close')[0].__id, '{"type":"click","x":12,"y":12}')
    await flush()
    assert.match(shell.errs.error, /notification-close-fault/, 'a discarded onClose promise cannot become an unhandled rejection')
    assert.deepEqual(contents(), ['persistent'])
    shell.errs.error = ''
  }, { failClose: true })
})

test('notification max evicts the oldest owner and releases its provider references', async () => {
  await withNotifications(async ({ click, phases, contents, providerState, empty }) => {
    for (let i = 0; i < 3; i++) { await click('notification-test-next'); await phases() }
    assert.deepEqual(contents(), ['item2', 'item3'])
    assert.equal(providerState().records, 2)
    assert.equal(providerState().refs, 2)
    await click('notification-test-close-all'); await phases(); empty()
  }, { max: 2 })
})

test('notification provider unmount cancels owned timers and retains unrelated runtime work', async () => {
  await withNotifications(async ({ click, phases, timers, empty, at, events, shell, providerState }) => {
    await click('notification-test-outsider')
    await click('notification-test-first'); await click('notification-test-second'); await phases()
    assert.equal(timers.stats().pending, 3)
    await click('notification-test-provider'); empty()
    assert.equal(providerState(), null)
    assert.equal(timers.stats().pending, 1, 'subtree cleanup cannot dispose other timers')
    const before = timers.stats().executed
    shell.take()
    await at(1000)
    assert.equal(timers.stats().executed, before)
    assert.equal(shell.take(), '', 'unmounted notification timers cannot emit late ops')
    assert.equal(events.includes('outsider'), false)
  })
})

for (const placement of ['top', 'bottom', 'top-left', 'top-right', 'bottom-left', 'bottom-right']) {
  test(`notification placement ${placement} reaches its original container class`, async () => {
    await withNotifications(async ({ click, phases, root }) => {
      await click('notification-test-persistent'); await phases()
      assert.equal(nodes(root, `n-notification-container--${placement}`).length, 1)
    }, { placement })
  })
}

test('notification lifecycle errors cannot be hidden by visible content disappearing', async () => {
  await assert.rejects(withNotifications(async ({ click, at, phases }) => {
    await click('notification-test-first'); await phases(); await at(100); await phases()
  }, { failAfterLeave: true }), /notification-after-leave-fault/)
})
