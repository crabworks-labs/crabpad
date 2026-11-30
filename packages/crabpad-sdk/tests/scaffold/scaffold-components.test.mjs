/**
 * Source facade and component scaffold contracts. Bundle only in memory through
 * the product SFC/naive/native-Vue plugins; never rewrite target/bundles here.
 * Node verifies Vue events and rect feedback, not native layout/pixel fidelity
 * (the latter belongs to --shot-ui and live-window acceptance).
 */
import test from 'node:test'
import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import { createHash } from 'node:crypto'
import { createRequire } from 'node:module'
import { dirname, join } from 'node:path'
import { fileURLToPath } from 'node:url'
import { runInNewContext } from 'node:vm'

const require = createRequire(new URL('../../../../ui/package.json', import.meta.url))
const { build } = require('esbuild')
const { parse, compileScript } = require('@vue/compiler-sfc')
const {
  NATIVE_VUE, CSSR_NATIVE, naiveEsmPlugin, nativeVuePlugin, vueSfcPlugin, createVueSfcPlugin,
} = createRequire(import.meta.url)('../helpers/native-ui-compiler.cjs')
const uiRoot = join(dirname(fileURLToPath(import.meta.url)), '../../../../ui')
const repoRoot = join(uiRoot, '..')
const pagePath = join(uiRoot, 'src', 'scaffold', 'App.vue')
const publicNames = [
  'AppButton', 'AppCard', 'AppConfigProvider', 'AppMessageProvider', 'AppNotificationProvider',
  'AppSelect', 'AppSwitch', 'appDarkTheme', 'useAppMessage', 'useAppNotification',
].sort()

function bundle(contents, extraPlugins = []) {
  return build({
    absWorkingDir: repoRoot,
    stdin: { contents, resolveDir: uiRoot, sourcefile: 'scaffold-test-entry.js' },
    bundle: true,
    write: false,
    format: 'cjs',
    platform: 'neutral',
    conditions: ['require', 'default'],
    mainFields: ['module', 'main'],
    define: {
      'process.env.NODE_ENV': '"production"',
      __VUE_OPTIONS_API__: 'true',
      __VUE_PROD_DEVTOOLS__: 'false',
      __VUE_PROD_HYDRATION_MISMATCH_DETAILS__: 'false',
    },
    target: 'es2020',
    minify: true,
    metafile: true,
    alias: { vue: NATIVE_VUE, '@css-render/vue3-ssr': CSSR_NATIVE },
    nodePaths: [join(uiRoot, 'node_modules')],
    plugins: [naiveEsmPlugin, nativeVuePlugin, ...extraPlugins, vueSfcPlugin],
    logLevel: 'silent',
  })
}

function evaluate(result, globals = {}) {
  const module = { exports: {} }
  const sandbox = { module, exports: module.exports, ...globals }
  runInNewContext(result.outputFiles[0].text, sandbox, { timeout: 10000 })
  sandbox.exports = module.exports
  return sandbox
}

function assertNativeInputs(result) {
  const inputs = Object.keys(result.metafile.inputs).map((p) => p.replace(/\\/g, '/'))
  assert.equal(inputs.some((p) => p.includes('@vue/runtime-dom')), false, 'runtime-dom must stay out')
  assert.equal(inputs.some((p) => p.includes('@css-render/vue3-ssr/')), false, 'real DOM style mounting must stay out')
  for (const file of ['cssr-native.js', 'vue-native.js']) {
    assert.ok(inputs.includes(`packages/crabpad-sdk/vue-native/${file}`), `bundle must consume the SDK adapter ${file}`)
  }
  return inputs
}

function text(node) {
  if (node.nodeType === 8) return ''
  if (node.nodeType === 3) return node.__text || ''
  return (node.textContent || '') + (node.__children || []).map(text).join('')
}

function findClass(root, name) {
  if (String(root.__className || '').split(/\s+/).includes(name)) return root
  for (const child of root.__children || []) {
    const found = findClass(child, name)
    if (found) return found
  }
  return null
}

function requiredClass(root, name) {
  const node = findClass(root, name)
  assert.ok(node, `missing .${name}`)
  return node
}

function sourceDescriptor() {
  const { descriptor, errors } = parse(readFileSync(pagePath, 'utf8'), { filename: pagePath })
  assert.deepEqual(errors, [])
  return descriptor
}

test('crabpad-ui resolves itself through package exports and exposes exactly the declared native aliases', async () => {
  const result = await bundle(`
    import * as api from 'crabpad-ui'
    import * as internal from './src/components/native/index.ts'
    export const names = Object.keys(api).sort()
    export const aliasesMatch = Object.keys(api).every((key) => api[key] === internal[key])
  `)
  const inputs = assertNativeInputs(result)
  assert.ok(inputs.some((p) => p.endsWith('ui/src/index.ts')), 'package self-reference must resolve the facade')
  assert.equal(inputs.some((p) => /ui\/src\/(?:stores|bridge|scaffold)\//.test(p)), false, 'facade must stay narrow')
  const { names, aliasesMatch } = evaluate(result).exports
  assert.deepEqual(Array.from(names), publicNames)
  assert.equal(aliasesMatch, true, 'public names must remain the original native component objects')
})

test('native runtime-dom guard still rejects a direct browser runtime import', async () => {
  await assert.rejects(
    bundle("import { createApp } from '@vue/runtime-dom'; export { createApp }"),
    /禁止.*@vue\/runtime-dom/,
  )
})

test('scaffold imports only vue and crabpad-ui, has local refs, and uses unscoped prefixed CSS', async () => {
  const descriptor = sourceDescriptor()
  assert.equal(descriptor.script, null, 'one script setup, no extra component module')
  const script = compileScript(descriptor, { id: 'scaffold-contract' })
  assert.deepEqual([...new Set(Object.values(script.imports).map((item) => item.source))].sort(), ['crabpad-ui', 'vue'])
  for (const [name, initial] of [['count', '0'], ['enabled', 'false'], ['selection', "'native'"], ['overlayOpen', 'false']]) {
    assert.match(descriptor.scriptSetup.content, new RegExp(`\\b${name}\\s*=\\s*ref(?:<[^>]+>)?\\(${initial}\\)`), `local ref ${name}`)
  }
  assert.doesNotMatch(descriptor.scriptSetup.content, /defineExpose|globalThis|\bwindow\b|\bdocument\b|\bfetch\s*\(/)
  assert.ok(descriptor.styles.length > 0)
  for (const style of descriptor.styles) {
    assert.equal(style.scoped, undefined, 'native styles are unscoped')
    const selectors = [...style.content.matchAll(/(?:^|})\s*([^{}]+)\{/g)].flatMap((match) => match[1].split(','))
    assert.ok(selectors.length > 0)
    for (const selector of selectors) assert.match(selector.trim(), /^\.scaffold-[\w-]+(?:\s|$)/, selector)
  }
  const result = await bundle("export { default } from './src/scaffold/App.vue'")
  const inputs = assertNativeInputs(result)
  assert.equal(inputs.some((p) => /ui\/src\/(?:stores|bridge|meeting|plugins)\//.test(p)), false, 'pure UI example must not import product services')
})

const pageHarness = `
  import { installPreviewTimers } from '../packages/crabpad-sdk/vue-native/runtime/host-shims.js'
  import { createRenderer, nextTick } from 'vue'
  import ScaffoldApp from './src/scaffold/App.vue'
  import { createShell, createTap } from '../packages/crabpad-sdk/vue-native/runtime/ops-core.js'
  const shell = createShell()
  const timers = installPreviewTimers(shell.onError)
  const renderer = createRenderer({ patchProp: shell.patchProp, ...shell.nodeOps })
  const app = renderer.createApp(ScaffoldApp)
  app.config.errorHandler = shell.onError
  app.config.warnHandler = shell.onWarn
  const root = shell.makeRoot('ROOT')
  app.mount(root)
  export { root, nextTick, timers }
  export const tap = createTap(shell)
  export const errors = shell.errs
  export const handlers = shell.HANDLERS
  // Generic attributes are authoritative in the emitted ops, not mirrored by
  // renderer-ops.patchProp onto the fake element's getAttribute() surface.
  export const attribute = (node, key) => {
    let value = null
    for (const op of shell.ops) {
      const [kind, id, name, next] = op.split(String.fromCharCode(31))
      if (kind === 'p' && Number(id) === node.__id && name === key) value = next
    }
    return value
  }
  export const rectNodes = () => [...shell.byId.values()]
  export const stop = () => { try { app.unmount() } finally { timers.dispose() } }
`

let pageBundle
function getPageBundle() {
  return pageBundle ||= bundle(pageHarness)
}

async function withPage(run) {
  const sandbox = evaluate(await getPageBundle(), { __vlineNowMs: () => 0 })
  const harness = sandbox.exports
  try {
    await harness.nextTick()
    assert.equal(harness.errors.error, '', 'initial render errors')
    assert.equal(harness.errors.warn, '', 'initial render warnings')
    await run(harness, sandbox)
    await harness.nextTick()
    assert.equal(harness.errors.error, '', 'interaction errors')
    assert.equal(harness.errors.warn, '', 'interaction warnings')
  } finally {
    harness.stop()
  }
}

async function click(harness, name) {
  const node = requiredClass(harness.root, name)
  assert.ok(harness.tap(node.__id, '{"type":"click","x":80,"y":80}') > 0, `click .${name}`)
  await harness.nextTick()
  return node
}

test('real scaffold components render exact initial readouts and update count/switch on ordinary clicks', async () => {
  await withPage(async (harness) => {
    const { root } = harness
    requiredClass(root, 'scaffold-root')
    assert.equal(text(requiredClass(root, 'scaffold-count')), 'Count: 0')
    assert.equal(text(requiredClass(root, 'scaffold-switch-state')), 'Enabled: no')
    assert.equal(text(requiredClass(root, 'scaffold-selection')), 'Selection: Native')
    assert.ok(requiredClass(root, 'scaffold-select'))
    await click(harness, 'scaffold-increment')
    assert.equal(text(requiredClass(root, 'scaffold-count')), 'Count: 1')
    const toggle = await click(harness, 'scaffold-switch')
    assert.equal(harness.attribute(toggle, 'aria-checked'), 'true')
    assert.equal(text(requiredClass(root, 'scaffold-switch-state')), 'Enabled: yes')
    await click(harness, 'scaffold-switch')
    assert.equal(harness.attribute(toggle, 'aria-checked'), 'false')
    assert.equal(text(requiredClass(root, 'scaffold-switch-state')), 'Enabled: no')
  })
})

test('real select options appear after rect feedback and Web selection updates the readout and closes the menu', async () => {
  await withPage(async (harness, sandbox) => {
    const select = requiredClass(harness.root, 'scaffold-select')
    const trigger = requiredClass(select, 'n-base-selection')
    assert.ok(harness.tap(trigger.__id, '{"type":"click","x":80,"y":160}') > 0)
    await harness.nextTick()
    // Geometry supplied by the test is not a native-layout assertion. It only
    // drives the same RO/Follower feedback that a settled native frame supplies.
    for (let round = 0; round < 4; round++) {
      for (const node of harness.rectNodes()) {
        const classes = String(node.__className || '')
        node.__rect = /n-base-selection/.test(classes) ? [40, 140, 260, 34] : [40, 174, 260, 160]
      }
      sandbox.__vlineViewport = { w: 960, h: 640 }
      sandbox.__vlineDispatchWindow('resize')
      sandbox.__vlineFlushResizeObservers()
      await harness.nextTick()
    }
    const options = harness.rectNodes().filter((node) =>
      node.__parent && String(node.__className || '').split(/\s+/).includes('n-base-select-option'))
    assert.deepEqual(Array.from(options, text).sort(), ['Native', 'Web'])
    const web = options.find((node) => text(node) === 'Web')
    assert.ok(harness.tap(web.__id, '{"type":"click","x":80,"y":220}') > 0)
    await harness.nextTick()
    assert.equal(text(requiredClass(harness.root, 'scaffold-selection')), 'Selection: Web')
    assert.ok(text(requiredClass(harness.root, 'scaffold-select')).includes('Web'), 'select label changed')
    const menu = findClass(harness.root, 'n-base-select-menu')
    assert.ok(menu, 'leave retains the menu until native frame completion')
    let now = 0
    sandbox.__vlineNowMs = () => now
    for (const time of [16, 32]) {
      now = time
      harness.timers.pump(); await harness.nextTick()
      for (const node of harness.rectNodes()) node.__setNativeFrame?.({ transitions: [], animations: [] })
      await harness.nextTick()
    }
    assert.equal(menu.style.display, 'none', 'v-show completion ' + JSON.stringify({
      id: menu.__id, classes: menu.__className, observerCount: menu.__nativeFrames?.size,
      display: menu.style.display, timers: harness.timers.stats(), wait: harness.timers.waitMs(),
    }))
  })
})

test('local overlay opens/closes through buttons and backdrop .self rejects an inside target', async () => {
  await withPage(async (harness) => {
    const { root, handlers } = harness
    assert.equal(findClass(root, 'scaffold-backdrop'), null)
    await click(harness, 'scaffold-open')
    const backdrop = requiredClass(root, 'scaffold-backdrop')
    const dialog = requiredClass(root, 'scaffold-dialog')
    assert.equal(harness.attribute(dialog, 'role'), 'dialog')
    assert.equal(harness.attribute(dialog, 'aria-modal'), 'true')
    const selfHandler = handlers.get(backdrop.__id).onClick
    selfHandler({ type: 'click', target: dialog, currentTarget: backdrop })
    await harness.nextTick()
    assert.equal(findClass(root, 'scaffold-backdrop'), backdrop, 'inside click must not close the overlay')
    assert.equal(text(requiredClass(root, 'scaffold-count')), 'Count: 0')
    await click(harness, 'scaffold-close')
    assert.equal(findClass(root, 'scaffold-backdrop'), null)
    await click(harness, 'scaffold-increment')
    assert.equal(text(requiredClass(root, 'scaffold-count')), 'Count: 1')
    await click(harness, 'scaffold-open')
    await click(harness, 'scaffold-backdrop')
    assert.equal(findClass(root, 'scaffold-backdrop'), null)
  })
})

// Test-only instrumentation captures the existing shell; no page-state probes or
// production exports are added. The actual ui.js and its SFC registry are bundled.
const captureEntryShell = {
  name: 'test-capture-ui-shell',
  setup(build) {
    build.onLoad({ filter: /[\\/]native[\\/]entries[\\/]ui\.js$/ }, (args) => ({
      contents: readFileSync(args.path, 'utf8').replace(
        'const shell = createShell()',
        'const shell = createShell(); globalThis.__scaffoldTestShell = shell',
      ),
      loader: 'js',
      resolveDir: dirname(args.path),
    }))
  },
}
let entryBundle
function getEntryBundle() {
  return entryBundle ||= bundle("import './native/entries/ui.js'", [captureEntryShell,
    createVueSfcPlugin({ sourceSeal: join(uiRoot, 'src/scaffold/LayoutFixture.vue') }),
  ])
}

test('AboutDialog preview uses the same dark provider as its product parent', async () => {
  const sandbox = evaluate(await getEntryBundle()), { VLINE } = sandbox
  VLINE.mount('AboutDialog', '{}')
  for (let i = 0; i < 4; i++) await Promise.resolve()
  const root = sandbox.__scaffoldTestShell.byId.get(1)
  const find = node => {
    if (node.tagName === 'BUTTON' && text(node).includes('清理缓存')) return node
    for (const child of node.__children || []) { const found = find(child); if (found) return found }
  }
  const button = find(root)
  assert.ok(button, 'actual about action must render')
  const vars = button.getAttribute('style') || button.style.cssText || ''
  assert.match(vars, /--n-text-color:\s*(?:rgba?\(255|#fff)/i, `dark about action cannot use light text #333639 on dark chrome: ${vars}`)
  assert.equal(JSON.parse(VLINE.diag()).error, '')
  VLINE.unmount()
})

test('existing ui entry privately mounts ScaffoldApp as a component object without state mutation probes', async () => {
  const sandbox = evaluate(await getEntryBundle())
  const { VLINE } = sandbox
  assert.equal(VLINE.mount('ScaffoldApp', '{}').includes('scaffold-root'), true)
  const diag = JSON.parse(VLINE.diag())
  assert.equal(diag.component, 'ScaffoldApp')
  assert.equal(diag.error, '')
  assert.equal(diag.warn, '')
  assert.equal(text(requiredClass(sandbox.__scaffoldTestShell.byId.get(1), 'scaffold-count')), 'Count: 0')
  assert.deepEqual(Object.keys(VLINE).sort(), [
    '__layoutSourceHash', 'diag', 'imageState', 'memReleaseDone', 'memTick', 'mount', 'openAndFlush', 'openConfirm',
    'setProps', 'setRects', 'take', 'tap', 'unmount', 'pumpTimers', 'timerWaitMs', 'transitionEvent', 'animationEvent',
  ].sort(), 'only generic runtime methods and the read-only fixture seal, no page-state setters')
  // The seal reads build-time source. Image replies only address matching image
  // requests; neither channel may become a generic page-state setter.
  const fixtureHash = createHash('sha256')
    .update(readFileSync(join(uiRoot, 'src/scaffold/LayoutFixture.vue'))).digest('hex')
  await Promise.resolve() // settle initial Vue jobs before taking the no-mutation snapshot
  const beforeOps = sandbox.__scaffoldTestShell.join()
  const beforeDiag = VLINE.diag()
  assert.equal(VLINE.__layoutSourceHash(), fixtureHash)
  assert.equal(VLINE.__layoutSourceHash({ count: 99, enabled: true, selection: 'web', overlayOpen: true }), fixtureHash)
  assert.equal(VLINE.__layoutSourceHash('f'.repeat(64)), fixtureHash, 'cannot overwrite the build-time seal')
  const nonImage = requiredClass(sandbox.__scaffoldTestShell.byId.get(1), 'scaffold-count')
  VLINE.imageState(JSON.stringify([{ id:nonImage.__id, request:0, generation:'1:0', status:'ready', width:99, height:99, count:99 }]))
  assert.throws(() => VLINE.imageState(JSON.stringify({ count:99, enabled:true })), /image-state payload/)
  assert.throws(() => VLINE.transitionEvent(JSON.stringify({ id: nonImage.__id, type: 'click', propertyName: 'opacity', elapsedTime: 0 })), /transition-event payload/)
  assert.throws(() => VLINE.animationEvent(JSON.stringify({ id: nonImage.__id, type: 'transitionend', animationName: 'spin', elapsedTime: 0 })), /animation-event payload/)
  VLINE.transitionEvent(JSON.stringify({ id: nonImage.__id, type: 'transitionend', propertyName: 'opacity', elapsedTime: 0.1, count: 99 }))
  VLINE.animationEvent(JSON.stringify({ id: nonImage.__id, type: 'animationend', animationName: 'spin', elapsedTime: 0.1, count: 99 }))
  await Promise.resolve() // a hidden ref setter would flush its render before these assertions
  assert.equal(sandbox.__scaffoldTestShell.join(), beforeOps, 'seal reads cannot queue UI mutations')
  assert.equal(VLINE.diag(), beforeDiag)
  assert.equal(text(requiredClass(sandbox.__scaffoldTestShell.byId.get(1), 'scaffold-count')), 'Count: 0')
  assert.equal(text(requiredClass(sandbox.__scaffoldTestShell.byId.get(1), 'scaffold-switch-state')), 'Enabled: no')
  assert.equal(text(requiredClass(sandbox.__scaffoldTestShell.byId.get(1), 'scaffold-selection')), 'Selection: Native')
  assert.equal(findClass(sandbox.__scaffoldTestShell.byId.get(1), 'scaffold-backdrop'), null)
  VLINE.unmount()
})

test('ui entry pumps delayed component updates, cancellation and unmount without page-state probes', async () => {
  let now = 0
  const module = { exports: {} }
  const sandbox = { module, exports: module.exports, __vlineNowMs: () => now }
  runInNewContext((await getEntryBundle()).outputFiles[0].text, sandbox, { timeout: 10000 })
  const { VLINE, __scaffoldTestShell: shell } = sandbox
  assert.equal(typeof VLINE.pumpTimers, 'function', 'preview entry must expose real callback pumping')
  assert.equal(typeof VLINE.timerWaitMs, 'function', 'preview entry must expose its next actual deadline')
  VLINE.mount('ScaffoldApp', '{}')
  await Promise.resolve()
  const root = shell.byId.get(1)
  const delayed = requiredClass(root, 'scaffold-delay')
  const cancel = requiredClass(root, 'scaffold-delay-cancel')
  const read = () => text(requiredClass(root, 'scaffold-delayed-count'))
  const press = async (node) => {
    for (const type of ['mousedown', 'mouseup', 'click']) VLINE.tap(node.__id, JSON.stringify({ type }))
    for (let i = 0; i < 4; i++) await Promise.resolve()
  }
  assert.equal(read(), 'Delayed: 0')
  assert.equal(VLINE.timerWaitMs(), '-1', 'the mounted example is idle')
  VLINE.take()
  await press(delayed)
  assert.equal(read(), 'Delayed: 0', 'scheduling does not synchronously change the readout')
  assert.equal(VLINE.take(), '', 'the full press chain must schedule without immediate render ops')
  assert.equal(JSON.parse(VLINE.diag()).timerRuntime.pending, 1, 'only the author timeout is pending')
  assert.equal(VLINE.timerWaitMs(), '1000')
  now = 999
  VLINE.pumpTimers(); await Promise.resolve()
  assert.equal(read(), 'Delayed: 0')
  now = 1000
  VLINE.pumpTimers(); await Promise.resolve()
  assert.equal(read(), 'Delayed: 1')
  assert.equal(JSON.parse(VLINE.diag()).error, '')

  VLINE.take()
  await press(delayed)
  await press(cancel)
  assert.equal(VLINE.take(), '', 'cancellation also needs no immediate repaint')
  assert.equal(VLINE.timerWaitMs(), '-1', 'cancel removes the only pending callback')
  now = 2100
  VLINE.pumpTimers(); await Promise.resolve()
  assert.equal(read(), 'Delayed: 1', 'cancel prevents the next due update')
  await press(delayed)
  VLINE.unmount()
  assert.equal(VLINE.timerWaitMs(), '-1')
  now = 3200
  assert.equal(VLINE.pumpTimers(), 0)
  assert.equal(JSON.parse(VLINE.diag()).timerRuntime.pending, 0)
})

test('real preview message button displays, expires, stacks and cleans up through ordinary events', async () => {
  let now = 0
  const module = { exports: {} }
  const sandbox = { module, exports: module.exports, __vlineNowMs: () => now }
  runInNewContext((await getEntryBundle()).outputFiles[0].text, sandbox, { timeout: 10000 })
  const { VLINE, __scaffoldTestShell: shell } = sandbox
  const settle = async () => { for (let i = 0; i < 4; i++) await Promise.resolve() }
  const finishPhases = async () => {
    const frame = async () => {
      const frames = Object.fromEntries([...shell.byId.values()].filter(el => el.__nativeFrames?.size)
        .map(el => {
          const height = el.style.maxHeight === '0' || el.style.maxHeight === '0px' ? 0 : 42
          el.__rect = [0, 0, 224, height]
          el.__setLayoutSize([224, height, 224, height, 0, 0, 224, height])
          return [el.__id, { transitions: [], animations: [], box: [0, 0, 224, height] }]
        }))
      VLINE.setRects(JSON.stringify({ frames }))
      await settle()
    }
    for (let round = 0; round < 2; round++) {
      now = (Math.floor(now / 16) + 1) * 16
      VLINE.pumpTimers(); await settle(); await frame()
    }
    await frame(); await frame()
  }
  const clean = () => {
    const diag = JSON.parse(VLINE.diag())
    assert.equal(diag.error, '')
    assert.equal(diag.warn, '')
  }
  const messages = () => {
    const container = findClass(shell.byId.get(1), 'n-message-container')
    return container ? text(container) : ''
  }
  VLINE.mount('ScaffoldApp', '{}')
  await settle()
  try {
    const button = requiredClass(shell.byId.get(1), 'scaffold-message')
    assert.equal(messages(), '')
    const press = async () => {
      for (const type of ['mousedown', 'mouseup', 'click']) VLINE.tap(button.__id, JSON.stringify({ type }))
      await settle(); clean()
    }
    await press()
    assert.match(messages(), /Preview message 1/)
    now = 1999; VLINE.pumpTimers(); await settle(); clean()
    assert.match(messages(), /Preview message 1/, 'message still visible before deadline')
    now = 2000; VLINE.pumpTimers(); await settle(); clean()
    assert.match(messages(), /Preview message 1/, 'duration starts leave, not instant detachment')
    await finishPhases(); clean()
    assert.equal(messages(), '')
    assert.equal(findClass(shell.byId.get(1), 'n-message-container'), null)
    assert.equal(JSON.parse(VLINE.diag()).timerRuntime.pending, 0)
    await press()
    now = 2050
    await press()
    assert.match(messages(), /Preview message 2/)
    assert.match(messages(), /Preview message 3/)
    now = 4032; VLINE.pumpTimers(); await settle(); clean()
    await finishPhases(); clean()
    assert.doesNotMatch(messages(), /Preview message 2/)
    assert.match(messages(), /Preview message 3/)
    VLINE.unmount(); await settle()
    assert.equal(VLINE.timerWaitMs(), '-1')
    now = 10000
    assert.equal(VLINE.pumpTimers(), 0)
    clean()
  } finally { VLINE.unmount() }
})

test('ui setRects maps ids, normalizes geometry, dispatches resize before RO, and retains queued ops', async () => {
  const sandbox = evaluate(await getEntryBundle())
  const { VLINE, __scaffoldTestShell: shell } = sandbox
  VLINE.mount('FileIcon', '{"name":"main.ts"}')
  const root = shell.byId.get(1)
  assert.equal(typeof VLINE.setRects, 'function', 'component host needs geometry feedback')
  const calls = []
  const onResize = () => {
    calls.push('resize')
    assert.deepEqual(Array.from(root.__rect), [12, 24, 960, 640], 'rects before resize')
    assert.equal(sandbox.__vlineViewport.w, 960)
    assert.equal(sandbox.__vlineViewport.h, 640)
  }
  sandbox.addEventListener('resize', onResize)
  const observer = new sandbox.ResizeObserver((entries) => {
    calls.push('observer')
    assert.equal(entries[0].target, root)
    assert.equal(entries[0].contentRect.width, 960)
    root.style.width = '960px'
  })
  observer.observe(root)
  const returned = VLINE.setRects(JSON.stringify({
    w: '960', h: '640', rects: { 1: ['12', 24, 960, '640'], 999999: [1, 2, 3, 4] },
  }))
  assert.deepEqual(calls, ['resize', 'observer'])
  assert.equal(returned, shell.join(), 'return shell.join, not an op-draining take')
  assert.match(returned, /y\x1f1\x1fwidth\x1f960px/)
  const stableRect = root.__rect
  VLINE.setRects('{"w":960,"h":640,"rects":{"1":[12,24,960,640]}}')
  assert.equal(root.__rect, stableRect, 'same rect does not trigger a new write')
  assert.deepEqual(calls, ['resize', 'observer'], 'unchanged frame is neither a window resize nor a content resize')
  observer.disconnect()
  sandbox.removeEventListener('resize', onResize)
  VLINE.setRects('{"w":0,"h":0,"rects":{"1":[1,2,3]}}')
  assert.equal(root.__rect, stableRect, 'skip malformed rects')
  VLINE.setRects('{"w":1000,"h":700,"rects":{"1":["bad",null,1000,700]}}')
  assert.deepEqual(Array.from(root.__rect), [0, 0, 1000, 700])
  assert.doesNotThrow(() => VLINE.setRects('{broken'))
  assert.match(JSON.parse(VLINE.diag()).error, /SyntaxError/, 'invalid feedback is diagnostic, not silent')
  VLINE.unmount()
})
