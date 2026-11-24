import test from 'node:test'
import assert from 'node:assert/strict'
import { createRequire } from 'node:module'
import { readFileSync } from 'node:fs'
import { dirname, join } from 'node:path'
import { fileURLToPath } from 'node:url'
import { runInNewContext } from 'node:vm'
import { build } from 'esbuild'

const require = createRequire(import.meta.url)
const { NATIVE_VUE, CSSR_NATIVE, naiveEsmPlugin, nativeVuePlugin } = require('../../tools/lib/ui-build-plugins.cjs')
const uiRoot = join(dirname(fileURLToPath(import.meta.url)), '..')
const repoRoot = join(uiRoot, '..')

// The test-only author is shared with the real QuickJS regression. Tests never
// mutate its message state or invoke private transition completion callbacks.
const entry = "export * from '../backend/tools/fixtures/message-lifecycle.js'"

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
