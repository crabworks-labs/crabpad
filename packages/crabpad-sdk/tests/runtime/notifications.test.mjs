import { test, describe } from 'node:test'
import assert from 'node:assert/strict'
import { createRequire } from 'node:module'
import { readFileSync } from 'node:fs'
import { dirname, join } from 'node:path'
import { fileURLToPath } from 'node:url'
import { runInNewContext } from 'node:vm'

const requireUi = createRequire(new URL('../../../../ui/package.json', import.meta.url))
const { build } = requireUi('esbuild')

await describe("Messages", async () => {
  const require = createRequire(import.meta.url)
  const { NATIVE_VUE, CSSR_NATIVE, naiveEsmPlugin, nativeVuePlugin } = require('../helpers/native-ui-compiler.cjs')
  const uiRoot = join(dirname(fileURLToPath(import.meta.url)), '../../../../ui')
  const repoRoot = join(uiRoot, '..')

  // The test-only author is shared with the real QuickJS regression. Tests never
  // mutate its message state or invoke private transition completion callbacks.
  const entry = "export * from '../packages/crabpad-sdk/tests/fixtures/message-lifecycle.js'"

  const bundled = new Map()
  function entryBundle(failingHook = false) {
    if (bundled.has(failingHook)) return bundled.get(failingHook)
    const failAfterLeave = {
      name: 'test-after-leave-error',
      setup(build) {
        build.onLoad({ filter: /[\\/]fixtures[\\/]message-lifecycle\.js$/ }, (args) => {
          const source = readFileSync(args.path, 'utf8')
          const hook = "onAfterLeave: () => events.push('left:' + label)"
          assert.equal(source.split(hook).length, 2, 'exact real callback injection point')
          return {
            contents: source.replace(hook, "onAfterLeave: () => { events.push('left:' + label); if (label === 'second') throw new Error('message-after-leave-fault') }"),
            loader: 'js', resolveDir: dirname(args.path),
          }
        })
      },
    }
    const result = build({
      absWorkingDir: repoRoot,
      stdin: { contents: entry, resolveDir: uiRoot, sourcefile: 'message-lifecycle-entry.js' },
      bundle: true, write: false, format: 'cjs', platform: 'neutral',
      conditions: ['require', 'default'], mainFields: ['module', 'main'],
      define: {
        'process.env.NODE_ENV': '"production"',
        __VUE_OPTIONS_API__: 'true', __VUE_PROD_DEVTOOLS__: 'false',
        __VUE_PROD_HYDRATION_MISMATCH_DETAILS__: 'false',
      },
      target: 'es2020', minify: true,
      alias: { vue: NATIVE_VUE, '@css-render/vue3-ssr': CSSR_NATIVE },
      nodePaths: [join(uiRoot, 'node_modules')],
      plugins: [naiveEsmPlugin, nativeVuePlugin, ...(failingHook ? [failAfterLeave] : [])], logLevel: 'silent',
    })
    bundled.set(failingHook, result)
    return result
  }

  function nodes(root, className) {
    const result = []
    const visit = (node) => {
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

  async function withMessages(run, failingHook = false, options = {}) {
    let now = 0
    const module = { exports: {} }
    const sandbox = { module, exports: module.exports, __vlineNowMs: () => now, __messageOptions: options }
    runInNewContext((await entryBundle(failingHook)).outputFiles[0].text, sandbox, { timeout: 10000 })
    const harness = module.exports
    assert.equal(harness.exportsReady.provider, true, 'public provider preserves original upstream identity')
    assert.equal(harness.exportsReady.api, true, 'public useAppMessage preserves the original API')
    const settle = async () => { await harness.nextTick(); await harness.nextTick() }
    const frame = async () => {
      // Lifecycle-only geometry, not a CSS/GPU timing substitute.
      for (const el of harness.shell.byId.values()) {
        const height = el.style?.maxHeight === '0' || el.style?.maxHeight === '0px' ? 0 : 42
        el.__rect = [0, 0, 224, height]
        el.__setLayoutSize?.([224, height, 224, height, 0, 0, 224, height])
        el.__setNativeFrame?.({ transitions: [], animations: [], box: [0, 0, 224, height] })
      }
      await settle()
    }
    const phases = async () => {
      now = (Math.floor(now / 16) + 1) * 16
      harness.timers.pump(); await settle(); await frame()
      now += 16
      harness.timers.pump(); await settle(); await frame()
      await frame(); await frame()
    }
    const clean = () => {
      assert.equal(harness.shell.errs.error, '', 'message lifecycle error diagnostic')
      assert.equal(harness.shell.errs.warn, '', 'message lifecycle warning diagnostic')
    }
    const click = async (className) => {
      const matches = nodes(harness.root, className)
      assert.equal(matches.length, 1, `expected one .${className}`)
      assert.ok(harness.tap(matches[0].__id, '{"type":"click","x":12,"y":12}') > 0)
      await settle()
      clean()
    }
    const at = async (time) => {
      now = time
      harness.timers.pump()
      await settle()
      clean()
    }
    try {
      await settle()
      assert.equal(harness.shell.errs.error, '', 'provider must mount without errors')
      assert.equal(harness.shell.errs.warn, '', 'provider must mount without warnings')
      const assertEmpty = () => {
        assert.deepEqual(contents(), [])
        assert.equal(nodes(harness.root, 'n-message-container').length, 0, 'the empty message container must be removed')
        const state = harness.providerState()
        if (state) {
          assert.equal(state.messages, 0, 'provider message records must be removed')
          assert.equal(state.refs, 0, 'provider instance references must be removed')
        }
      }
      const contents = () => nodes(harness.root, 'message-test-content').map(text)
      await run({ ...harness, click, at, settle, frame, phases, contents, assertEmpty, sandbox })
      await settle()
      clean()
    } finally { harness.stop() }
  }

  test('public message provider and API preserve upstream identity', async () => {
    await withMessages(async ({ assertEmpty }) => assertEmpty())
  })

  test('message entry waits for measured native geometry and a collapsed starting frame', async () => {
    await withMessages(async ({ click, root, settle, shell }) => {
      await click('message-test-second')
      const wrapper = nodes(root, 'n-message-wrapper')[0]
      assert.notEqual(wrapper.style.maxHeight, '0px', 'native entry cannot use offsetHeight before layout as a zero target')
      const layout = async height => {
        wrapper.__rect = [0, 0, 224, height]
        wrapper.__setLayoutSize([224, height, 224, height, 0, 0, 224, height])
        wrapper.__setNativeFrame({ transitions: [], animations: [], box: [0, 0, 224, height] })
        await settle()
      }
      await layout(42)
      assert.equal(wrapper.style.maxHeight, '0')
      assert.equal(wrapper.style.transition, 'none', 'seed the collapsed box without transition')
      await layout(0)
      assert.equal(wrapper.style.maxHeight, '42px')
      assert.equal(wrapper.style.transition, '', 'start expansion only after the collapsed native frame')
      assert.equal(shell.errs.error, '')
    })
  })

  test('message leave retains its measured starting target until native layout has seeded it', async () => {
    await withMessages(async ({ click, root, phases, settle }) => {
      await click('message-test-second'); await phases()
      const wrapper = nodes(root, 'n-message-wrapper')[0]
      wrapper.__rect = [0, 0, 224, 42]
      wrapper.__setLayoutSize([224, 42, 224, 42, 0, 0, 224, 42])
      await click('n-message__close')
      assert.equal(nodes(root, 'n-message-wrapper')[0].__id, wrapper.__id, 'leave retains the original wrapper')
      assert.equal(wrapper.style.maxHeight, '42px', 'onLeave cannot erase the measured target in the same ops batch')
      wrapper.__setNativeFrame({ transitions: [], animations: [], box: [0, 0, 224, 42] })
      await settle()
      assert.equal(wrapper.style.maxHeight, '0')
    })
  })

  test('message teardown during measurement removes callbacks and cannot emit late style writes', async () => {
    await withMessages(async ({ click, root, settle, shell, timers, assertEmpty }) => {
      await click('message-test-second')
      const wrapper = nodes(root, 'n-message-wrapper')[0]
      assert.ok(wrapper.__nativeFrames.size >= 2, 'geometry measurement and Transition have independent ownership')
      await click('message-test-toggle'); assertEmpty()
      assert.equal(wrapper.__nativeFrames.size, 0)
      assert.equal(wrapper.hasAttribute('__nativeFrameObserver'), false)
      assert.equal(timers.stats().pending, 0)
      shell.take()
      wrapper.__rect = [0, 0, 224, 42]
      wrapper.__setNativeFrame({ transitions: [], animations: [], box: [0, 0, 224, 42] })
      await settle()
      assert.equal(shell.take(), '', 'late layout cannot restart an unmounted expansion')
    })
  })

  test('real message automatically leaves and releases its content at the deadline', async () => {
    await withMessages(async ({ click, at, phases, contents, events, timers, assertEmpty }) => {
      assertEmpty()
      await click('message-test-first')
      assert.deepEqual(contents(), ['first'])
      await at(99)
      assert.deepEqual(contents(), ['first'], 'message must remain before its duration')
      await at(100)
      assert.deepEqual(contents(), ['first'], 'expiry begins leave; it does not skip CSS phases')
      await phases()
      assertEmpty()
      assert.deepEqual(Array.from(events).sort(), ['left:first', 'unmounted:first'])
      assert.equal(timers.stats().pending, 0)
    })
  })

  test('real message durations and identities remain independent when stacked', async () => {
    await withMessages(async ({ click, at, phases, contents, events, timers }) => {
      await click('message-test-first')
      await at(50)
      await click('message-test-second')
      assert.deepEqual(contents(), ['first', 'second'])
      await at(100)
      assert.deepEqual(contents(), ['first', 'second'], 'only the first starts leaving')
      await phases()
      assert.deepEqual(contents(), ['second'])
      assert.equal(Array.from(events).filter(event => event === 'left:first').length, 1)
      assert.equal(Array.from(events).includes('left:second'), false)
      await at(299)
      assert.deepEqual(contents(), ['second'])
      await at(300)
      assert.deepEqual(contents(), ['second'])
      await phases()
      assert.deepEqual(contents(), [])
      assert.equal(Array.from(events).filter(event => event === 'left:second').length, 1)
      assert.equal(timers.stats().pending, 0)
    })
  })

  test('manual message destroy cancels its deadline and cannot close a later message', async () => {
    await withMessages(async ({ click, at, phases, contents, events, timers }) => {
      await click('message-test-first')
      await at(40)
      await click('message-test-close-first')
      assert.deepEqual(contents(), ['first'], 'manual destroy retains the leaving node')
      await phases()
      assert.deepEqual(contents(), [])
      assert.equal(timers.stats().pending, 0, 'manual removal must cancel the old timeout')
      await click('message-test-close-first')
      await click('message-test-second')
      await at(100)
      assert.deepEqual(contents(), ['second'], 'old first deadline must not remove the replacement')
      assert.equal(Array.from(events).filter(event => event === 'left:first').length, 1)
      await at(330)
      await phases()
      assert.deepEqual(contents(), [])
      assert.equal(timers.stats().pending, 0)
    })
  })

  test('message regression rejects afterLeave errors even when the visible content disappears', async () => {
    await assert.rejects(withMessages(async ({ click, at, phases, contents }) => {
      await click('message-test-second')
      await at(250)
      await phases()
      assert.deepEqual(contents(), [])
    }, true), /message-after-leave-fault/)
  })

  test('message default duration begins at mount while duration zero remains persistent', async () => {
    await withMessages(async ({ click, at, phases, contents, assertEmpty }) => {
      await click('message-test-default'); await click('message-test-persistent'); await phases()
      await at(2999); assert.deepEqual(contents(), ['default', 'persistent'])
      await at(3000); assert.deepEqual(contents(), ['default', 'persistent'], 'default expiry starts leave rather than skipping it')
      await phases(); assert.deepEqual(contents(), ['persistent'])
      await at(100000); assert.deepEqual(contents(), ['persistent'])
      await click('message-test-close-all'); await phases(); assertEmpty()
    })
  })

  test('message provider duration is used only when a handle omits an explicit duration', async () => {
    await withMessages(async ({ click, at, phases, contents, assertEmpty }) => {
      await click('message-test-default'); await click('message-test-first'); await phases()
      await at(99); assert.deepEqual(contents(), ['default', 'first'])
      await at(100); await phases(); assert.deepEqual(contents(), ['default'])
      await at(499); assert.deepEqual(contents(), ['default'])
      await at(500); await phases(); assertEmpty()
    }, false, { duration: 500 })
  })

  for (const type of ['info', 'success', 'warning', 'error', 'loading']) {
    test(`public message ${type} creates the original type-specific component`, async () => {
      await withMessages(async ({ click, phases, root, contents, assertEmpty }) => {
        await click('message-test-type-' + type); await phases()
        assert.deepEqual(contents(), [type])
        assert.equal(nodes(root, 'n-message--' + type + '-type').length, 1)
        assert.equal(nodes(root, 'n-message__icon--' + type + '-type').length, 1)
        await click('message-test-close-all'); await phases(); assertEmpty()
      })
    })
  }

  test('message create defaults to the original default type with no synthetic icon', async () => {
    await withMessages(async ({ click, phases, root }) => {
      await click('message-test-default'); await phases()
      assert.equal(nodes(root, 'n-message--default-type').length, 1)
      assert.equal(nodes(root, 'n-message__icon').length, 0)
    })
  })

  test('message reactive update preserves its owner and switches content type and closability', async () => {
    await withMessages(async ({ click, phases, root, contents, assertEmpty }) => {
      await click('message-test-persistent'); await phases()
      const owner = nodes(root, 'n-message-wrapper')[0].__id
      await click('message-test-update'); await phases()
      assert.equal(nodes(root, 'n-message-wrapper')[0].__id, owner)
      assert.deepEqual(contents(), ['updated'])
      assert.equal(nodes(root, 'n-message--success-type').length, 1)
      assert.equal(nodes(root, 'n-message__close').length, 0)
      await click('message-test-close-all'); await phases(); assertEmpty()
    })
  })

  test('message hover pauses its deadline and leaving restarts the full duration', async () => {
    await withMessages(async ({ click, phases, root, at, tap, settle, contents, assertEmpty }) => {
      await click('message-test-first'); await phases()
      const wrapper = nodes(root, 'n-message-wrapper')[0]
      await at(60)
      tap(wrapper.__id, '{"type":"mouseenter","x":12,"y":12}'); await settle()
      await at(1000); assert.deepEqual(contents(), ['first'])
      tap(wrapper.__id, '{"type":"mouseleave","x":12,"y":12}'); await settle()
      await at(1099); assert.deepEqual(contents(), ['first'])
      await at(1100); await phases(); assertEmpty()
    }, false, { keepAliveOnHover: true })
  })

  test('message close callback is a notification rather than a false-return veto', async () => {
    await withMessages(async ({ click, phases, events, assertEmpty }) => {
      await click('message-test-persistent'); await phases()
      await click('n-message__close'); await phases(); assertEmpty()
      assert.equal(events.filter(event => event === 'closed:persistent').length, 1)
    })
  })

  test('message synchronous close failure reaches diagnostics without hiding the owner', async () => {
    await withMessages(async ({ click, phases, root, tap, settle, shell, contents }) => {
      await click('message-test-persistent'); await phases()
      tap(nodes(root, 'n-message__close')[0].__id, '{"type":"click","x":12,"y":12}')
      await settle()
      assert.match(shell.errs.error, /message-close-fault/)
      assert.deepEqual(contents(), ['persistent'])
      shell.errs.error = ''
    }, false, { failClose: true })
  })

  test('message asynchronous close callback failure reaches diagnostics without an unhandled rejection', async () => {
    await withMessages(async ({ click, phases, root, tap, settle, shell }) => {
      await click('message-test-persistent'); await phases()
      tap(nodes(root, 'n-message__close')[0].__id, '{"type":"click","x":12,"y":12}')
      await settle()
      assert.match(shell.errs.error, /message-close-async-fault/, 'a callback returned Promise cannot be discarded')
      shell.errs.error = ''
      await phases()
    }, false, { failClose: 'async' })
  })

  test('message max evicts the oldest owner and releases its provider references', async () => {
    await withMessages(async ({ click, phases, contents, providerState, assertEmpty }) => {
      for (let i = 0; i < 3; i++) { await click('message-test-next'); await phases() }
      assert.deepEqual(contents(), ['item2', 'item3'])
      assert.equal(providerState().messages, 2)
      assert.equal(providerState().refs, 2)
      await click('message-test-close-all'); await phases(); assertEmpty()
    }, false, { max: 2 })
  })

  for (const placement of ['top', 'bottom', 'top-left', 'top-right', 'bottom-left', 'bottom-right']) {
    test(`message placement ${placement} reaches the original provider container`, async () => {
      await withMessages(async ({ click, phases, root }) => {
        await click('message-test-persistent'); await phases()
        assert.equal(nodes(root, 'n-message-container--' + placement).length, 1)
      }, false, { placement })
    })
  }

  test('message options remove close and icon elements rather than only hiding their text', async () => {
    await withMessages(async ({ click, phases, root }) => {
      await click('message-test-persistent'); await phases()
      assert.equal(nodes(root, 'n-message__close').length, 0)
      assert.equal(nodes(root, 'n-message__icon').length, 0)
    }, false, { closable: false, showIcon: false })
  })

  test('message destroy before its measurement frame cannot revive entry or retain timers', async () => {
    await withMessages(async ({ click, root, frame, phases, assertEmpty, timers }) => {
      await click('message-test-first')
      const wrapper = nodes(root, 'n-message-wrapper')[0]
      await click('message-test-close-first')
      await frame(); assert.equal(wrapper.style.maxHeight, '0')
      await phases(); assertEmpty()
      assert.equal(wrapper.__nativeFrames.size, 0)
      assert.equal(timers.stats().pending, 0)
    })
  })

  test('provider subtree unmount clears its own callbacks without disposing the runtime', async () => {
    await withMessages(async ({ click, at, phases, contents, events, timers, assertEmpty, shell, sandbox }) => {
      let unrelated = 0
      const other = sandbox.setTimeout(() => { unrelated++ }, 2000)
      await click('message-test-first')
      await click('message-test-second')
      await phases()
      assert.equal(timers.stats().pending, 3, 'finished enters leave only two message timers plus one unrelated owner')
      await at(40)
      await click('message-test-toggle')
      assertEmpty()
      assert.equal(timers.stats().pending, 1, 'provider cancels its timers but preserves other owners')
      assert.deepEqual(Array.from(events).filter(event => event.startsWith('unmounted:')).sort(), ['unmounted:first', 'unmounted:second'])
      shell.take()
      const executed = timers.stats().executed
      await at(1000)
      assert.equal(timers.stats().executed, executed, 'no callbacks from the removed provider')
      assert.equal(shell.take(), '', 'no orphan DOM operations after provider unmount')
      await click('message-test-toggle')
      await click('message-test-first')
      assert.deepEqual(contents(), ['first'], 'a new provider remains usable in the same runtime')
      await at(1100)
      await phases()
      assertEmpty()
      assert.equal(timers.stats().pending, 1)
      await at(2000)
      assert.equal(unrelated, 1, 'unrelated timer still executes')
      sandbox.clearTimeout(other)
      assert.equal(timers.stats().pending, 0)
    })
  })
})

await describe("Notifications", async () => {
  const require = createRequire(import.meta.url)
  const { NATIVE_VUE, CSSR_NATIVE, naiveEsmPlugin, nativeVuePlugin } = require('../helpers/native-ui-compiler.cjs')
  const uiRoot = join(dirname(fileURLToPath(import.meta.url)), '../../../../ui')
  const built = await build({
    stdin: { resolveDir: uiRoot, contents: `
    import * as sdk from './src/components/native/index.ts'
    import { NNotificationProvider, useNotification } from 'naive-ui/es/notification'
    import { createRenderer, defineComponent, h, nextTick, onBeforeUnmount, ref } from 'vue'
    import { createShell, createTap } from '../packages/crabpad-sdk/vue-native/runtime/ops-core.js'
    import { installPreviewTimers } from '../packages/crabpad-sdk/vue-native/runtime/host-shims.js'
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
})
