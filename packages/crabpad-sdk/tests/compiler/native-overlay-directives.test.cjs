'use strict'
const test = require('node:test')
const assert = require('node:assert/strict')
const path = require('node:path')
const vm = require('node:vm')
const fs = require('node:fs')
const esbuild = require('../../../../ui/node_modules/esbuild')
const { NATIVE_VUE, CSSR_NATIVE, nativeVuePlugin, naiveEsmPlugin } = require('../helpers/native-ui-compiler.cjs')
const { createBuildSources } = require('../../project/scaffold-dev.cjs')
const { NativeUiCompiler } = require('../../build/ui-build-plugins.cjs')
const { jsPackages } = require('../../licenses/audit-scaffold-licenses.cjs')

const root = path.resolve(__dirname, '../../../..')
const modules = path.join(root, 'ui/node_modules')
const hasPackage = (inputs, name) => inputs.some(file => file.replace(/\\/g, '/').split('/node_modules/').at(-1).startsWith(name + '/')
  && /(?:^|[\\/])node_modules[\\/]/.test(file))
let compiled
function compile() {
  if (!compiled) compiled = esbuild.build({
    absWorkingDir: root, write: false, bundle: true, metafile: true, format: 'cjs', platform: 'neutral',
    conditions: ['require', 'default'], mainFields: ['module', 'main'], logLevel: 'silent', nodePaths: [modules],
    alias: { vue: NATIVE_VUE, '@css-render/vue3-ssr': CSSR_NATIVE },
    define: { 'process.env.NODE_ENV': '"production"', __VUE_OPTIONS_API__: 'true', __VUE_PROD_DEVTOOLS__: 'false' },
    plugins: [naiveEsmPlugin, nativeVuePlugin],
    stdin: { resolveDir: root, contents: `
      import './packages/crabpad-sdk/vue-native/runtime/host-shims.js'
      globalThis.MutationObserver ||= class { observe() {} disconnect() {} takeRecords() { return [] } }
      import { createShell, createTap } from './packages/crabpad-sdk/vue-native/runtime/ops-core.js'
      import { createRenderer, h, withDirectives, nextTick, ref } from 'vue'
      import { clickoutside, mousemoveoutside, zindexable } from 'vdirs'
      import { NPopover } from 'naive-ui/es/popover'
      import { NSelect } from 'naive-ui/es/select'
      function mount(render) {
        const shell = createShell()
        const root = shell.makeRoot('body')
        const app = createRenderer({ ...shell.nodeOps, patchProp: shell.patchProp }).createApp({ render })
        app.config.errorHandler = shell.onError
        app.config.warnHandler = shell.onWarn
        app.mount(root)
        const find = id => [...shell.byId.values()].find(el => el.getAttribute?.('id') === id && root.contains(el))
        return { app, shell, find }
      }
      const fire = (el, type, options) => el.dispatchEvent(new MouseEvent(type, { bubbles: true, button: 0, ...options }))
      const press = (down, up = down, options) => { fire(down, 'mousedown', options); fire(up, 'mouseup', options); fire(up, 'click', options) }
      export async function directives() {
        const events = [], visible = ref(true), generation = ref(0), raised = ref(false), fixed = ref(47)
        const { app, shell, find } = mount(() => h('main', [
          visible.value && withDirectives(h('section', { id: 'inside' }, [h('span', { id: 'descendant' })]), [
            [clickoutside, generation.value === 0 ? e => events.push('first:' + e.target.getAttribute('id'))
              : e => events.push('second:' + e.target.getAttribute('id')), undefined, { capture: true }],
            [mousemoveoutside, e => events.push('move:' + e.target.getAttribute('id'))],
          ]),
          h('button', { id: 'outside', onMouseup: e => e.stopPropagation() }),
          withDirectives(h('div', { id: 'first' }), [[zindexable, { enabled: true }]]),
          withDirectives(h('div', { id: 'raised' }), [[zindexable, { enabled: raised.value }]]),
          withDirectives(h('div', { id: 'fixed' }), [[zindexable, { enabled: true, zIndex: fixed.value }]]),
        ]))
        const inside = find('descendant'), outside = find('outside')
        const initialExplicit = find('fixed').style.zIndex
        press(inside)
        press(inside, outside)
        press(outside, inside)
        fire(outside, 'mouseup')
        press(outside, outside, { button: 2 })
        fire(inside, 'mousemove')
        const afterInside = events.splice(0)
        press(outside)
        fire(outside, 'mousemove')
        const afterOutside = events.splice(0)
        fire(outside, 'touchstart')
        fire(outside, 'touchcancel')
        fire(outside, 'touchend')
        fire(outside, 'touchstart')
        fire(inside, 'touchend')
        fire(outside, 'touchstart')
        fire(outside, 'touchend')
        const touchEvents = events.splice(0)
        generation.value++
        raised.value = true
        fixed.value = -1
        await nextTick()
        press(outside)
        const afterUpdate = events.splice(0)
        const order = Number(find('raised').style.zIndex) > Number(find('first').style.zIndex)
        const explicit = find('fixed').style.zIndex
        raised.value = false
        await nextTick()
        const retained = Number(find('raised').style.zIndex) > Number(find('first').style.zIndex)
        visible.value = false
        await nextTick()
        press(outside)
        fire(outside, 'mousemove')
        const afterUnmount = events.splice(0)
        const remainingListeners = Object.values(document.__listeners).flat().length
        app.unmount()
        const next = mount(() => withDirectives(h('div', { id: 'fresh' }), [[zindexable, { enabled: true }]]))
        const reusedBase = next.find('fresh').style.zIndex
        next.app.unmount()
        return JSON.stringify({ afterInside, afterOutside, touchEvents, afterUpdate, order, initialExplicit, explicit, retained, afterUnmount, remainingListeners, reusedBase, errors: shell.errs })
      }
      export async function productPointer() {
        const events = []
        const { app, shell, find } = mount(() => h('main', [
          withDirectives(h('div', { id: 'panel' }, [h('span', { id: 'inside' })]), [
            [clickoutside, e => events.push('outside:' + e.target.getAttribute('id')), undefined, { capture: true }],
            [mousemoveoutside, e => events.push('move:' + e.target.getAttribute('id'))],
          ]),
          h('button', { id: 'outside', onMouseup: () => events.push('control') }),
        ]))
        const starterTap = createTap(shell)
        starterTap(find('outside').__id, '{"type":"mousedown"}')
        starterTap(find('outside').__id, '{"type":"mouseup"}')
        const starterEvents = events.splice(0)
        const tap = createTap(shell, { physicalOutside: true })
        const send = (id, type) => tap(find(id).__id, JSON.stringify({ type }))
        send('outside', 'vline-outside-down')
        send('outside', 'mousedown')
        send('outside', 'mouseup')
        const beforeRelease = events.splice(0)
        send('inside', 'vline-outside-up')
        send('inside', 'vline-outside-move')
        const afterCross = events.splice(0)
        send('outside', 'vline-outside-down')
        send('outside', 'vline-outside-up')
        send('outside', 'vline-outside-move')
        app.unmount()
        return JSON.stringify({ starterEvents, beforeRelease, afterCross, events, errors: shell.errs })
      }
      export async function components() {
        const changes = []
        const { app, shell, find } = mount(() => h('main', [
          h(NPopover, { defaultShow: true, trigger: 'click', animated: false, 'onUpdate:show': show => changes.push('click:' + show) }, {
            trigger: () => h('button', { id: 'trigger' }), default: () => h('span', { id: 'popover-content' }),
          }),
          h(NPopover, { defaultShow: true, trigger: 'hover', animated: false, delay: 0, duration: 0, 'onUpdate:show': show => changes.push('hover:' + show) }, {
            trigger: () => h('button', { id: 'hover-trigger' }), default: () => h('span', { id: 'hover-content' }),
          }),
          h(NSelect, { show: true, virtualScroll: false, options: [{ label: 'one', value: 1 }], 'onUpdate:show': show => changes.push('select:' + show) }),
          h('button', { id: 'outside' }),
        ]))
        const outside = find('outside')
        press(find('popover-content'))
        fire(find('hover-content'), 'mousemove')
        fire(find('hover-trigger'), 'mousemove')
        const before = changes.splice(0)
        press(outside)
        fire(outside, 'mousemove')
        await nextTick()
        const after = changes.splice(0)
        app.unmount()
        return JSON.stringify({ before, after, errors: shell.errs })
      }
    ` },
  })
  return compiled
}
async function runtime() {
  const built = await compile()
  const module = { exports: {} }
  vm.runInNewContext(built.outputFiles[0].text, { module, exports: module.exports }, { timeout: 10000 })
  return module.exports
}

test('native bundle retains Naive UI and Vueuc but replaces all vdirs module inputs', async () => {
  const inputs = Object.keys((await compile()).metafile.inputs)
  assert.ok(hasPackage(inputs, 'naive-ui'), 'real Naive UI components are bundled')
  assert.ok(hasPackage(inputs, 'vueuc'), 'real Vueuc follower is bundled')
  assert.ok(!hasPackage(inputs, 'vdirs'), 'published vdirs must not enter the native bundle')
  assert.ok(inputs.some(file => file.replace(/\\/g, '/').endsWith('/runtime/overlay-directives.js')), 'native directive source is a real input')
  const tempRoot = path.resolve(root, process.env.CARGO_TARGET_DIR || 'target', 'tmp')
  fs.mkdirSync(tempRoot, { recursive: true })
  const temporary = fs.mkdtempSync(path.join(tempRoot, 'native-directive-license-'))
  try {
    const metafile = path.join(temporary, 'metafile.json')
    fs.writeFileSync(metafile, JSON.stringify((await compile()).metafile))
    const packages = jsPackages(metafile, { root, lockfile: path.join(root, 'ui/package-lock.json') })
    assert.ok(packages.some(pkg => pkg.name === 'naive-ui'))
    assert.ok(packages.some(pkg => pkg.name === 'vueuc'))
    assert.ok(!packages.some(pkg => pkg.name === 'vdirs'), 'license inventory derives from actual metafile inputs')
  } finally {
    fs.rmSync(temporary, { recursive: true, force: true })
  }
})

test('overlay directives use the native event path, update bindings, keep stacking, and release listeners', async () => {
  const result = JSON.parse(await (await runtime()).directives())
  assert.deepEqual(result, {
    afterInside: [], afterOutside: ['first:outside', 'move:outside'],
    touchEvents: ['move:outside', 'move:outside', 'move:outside', 'first:outside'], afterUpdate: ['second:outside'],
    order: true, initialExplicit: '47', explicit: '-1', retained: true, afterUnmount: [], remainingListeners: 0, reusedBase: '2000', errors: { error: '', warn: '' },
  })
})

test('product tap preserves control handlers but outside detection uses physical press and release', async () => {
  assert.deepEqual(JSON.parse(await (await runtime()).productPointer()), {
    starterEvents: ['outside:outside', 'control'], beforeRelease: ['control'], afterCross: [], events: ['outside:outside', 'move:outside'], errors: { error: '', warn: '' },
  })
})

test('Naive UI Popover hover and click dismissal and Select outside dismissal use the replacement', async () => {
  const result = JSON.parse(await (await runtime()).components())
  assert.deepEqual(result.before, ['select:false'], 'a press on the popover is outside the select but not the popover')
  assert.deepEqual(result.after.sort(), ['click:false', 'hover:false', 'select:false'])
  assert.deepEqual(result.errors, { error: '', warn: '' })
})

test('SDK build snapshots the local directive source and rejects unsupported deep imports', async () => {
  const { createNativeVuePlugin } = new NativeUiCompiler(modules)
  const sources = createBuildSources()
  const settings = { absWorkingDir: root, bundle: true, write: false, metafile: true, logLevel: 'silent',
    nodePaths: [modules], plugins: [createNativeVuePlugin({ readSource: sources.read }), sources.plugin] }
  const built = await esbuild.build({ ...settings, stdin: { resolveDir: root, contents: 'export { zindexable } from "vdirs"' } })
  const files = Object.keys(built.metafile.inputs).filter(file => file !== '<stdin>').map(file => path.resolve(root, file))
  sources.verify(files)
  assert.ok(files.some(file => path.basename(file) === 'overlay-directives.js'), 'SDK snapshots our actual runtime input')
  await assert.rejects(esbuild.build({ ...settings, stdin: { resolveDir: root, contents: 'import "vdirs/es/clickoutside"' } }), /only support the vdirs root entry/i)
})
