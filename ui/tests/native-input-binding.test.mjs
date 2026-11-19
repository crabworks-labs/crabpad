import test from 'node:test'
import assert from 'node:assert/strict'
import { build } from 'esbuild'
import { createRequire } from 'node:module'
import { dirname, join } from 'node:path'
import { fileURLToPath } from 'node:url'
import { runInNewContext } from 'node:vm'

const require = createRequire(import.meta.url)
const { NATIVE_VUE, nativeVuePlugin } = require('../../tools/lib/ui-build-plugins.cjs')
const uiRoot = join(dirname(fileURLToPath(import.meta.url)), '..')
const built = await build({
  stdin: { contents: `
    import './native/components/host-shims.js'
    export { vModelText, withKeys } from 'vue'
    export { createShell } from './native/components/ops-core.js'
  `, resolveDir: uiRoot },
  bundle: true, write: false, format: 'cjs', platform: 'neutral', target: 'es2020',
  conditions: ['require', 'default'], mainFields: ['module', 'main'],
  define: { 'process.env.NODE_ENV': '"production"', __VUE_OPTIONS_API__: 'true', __VUE_PROD_DEVTOOLS__: 'false' },
  alias: { vue: NATIVE_VUE }, nodePaths: [join(uiRoot, 'node_modules')], plugins: [nativeVuePlugin], logLevel: 'silent',
})
function api() {
  const module = { exports: {} }
  runInNewContext(built.outputFiles[0].text, { module, exports: module.exports }, { timeout: 10000 })
  return module.exports
}

test('v-model replaces its model assigner when a reused input changes bindings', () => {
  const { createShell, vModelText } = api()
  const shell = createShell()
  const el = shell.nodeOps.createElement('input')
  const first = [], second = []
  const binding = { value: 'first', modifiers: {} }
  vModelText.created(el, binding, { props: { 'onUpdate:modelValue': value => first.push(value) } })
  vModelText.mounted(el, binding)
  vModelText.beforeUpdate(el, { value: 'second', modifiers: {} }, { props: { 'onUpdate:modelValue': value => second.push(value) } })
  el.value = 'typed'
  el.dispatchEvent({ type: 'input' })
  assert.deepEqual(first, [])
  assert.deepEqual(second, ['typed'])
  vModelText.beforeUnmount(el)
})

test('v-model does not overwrite the DOM value during a composition', () => {
  const { createShell, vModelText } = api()
  const shell = createShell()
  const el = shell.nodeOps.createElement('input')
  const values = []
  const vnode = { props: { 'onUpdate:modelValue': value => values.push(value) } }
  vModelText.created(el, { modifiers: {} }, vnode)
  vModelText.mounted(el, { value: 'initial' })
  el.composing = true
  el.value = 'pending'
  vModelText.beforeUpdate(el, { value: 'parent update', modifiers: {} }, vnode)
  assert.equal(el.value, 'pending', 'composition remains native-owned until it ends')
  el.dispatchEvent({ type: 'input' })
  assert.deepEqual(values, [])
  el.composing = false
  el.value = 'confirmed'
  el.dispatchEvent({ type: 'input' })
  assert.deepEqual(values, ['confirmed'])
  vModelText.beforeUnmount(el)
})

test('v-model handles an array of update callbacks in declaration order', () => {
  const { createShell, vModelText } = api()
  const shell = createShell()
  const el = shell.nodeOps.createElement('textarea')
  const seen = []
  vModelText.created(el, { modifiers: {} }, { props: { 'onUpdate:modelValue': [value => seen.push(`a:${value}`), value => seen.push(`b:${value}`)] } })
  vModelText.mounted(el, { value: '' })
  el.value = 'changed'
  el.dispatchEvent({ type: 'input' })
  assert.deepEqual(seen, ['a:changed', 'b:changed'])
  assert.equal(shell.errs.error, '')
})

test('v-model lazy trim number still emits only on change and cleans up', () => {
  const { createShell, vModelText } = api()
  const shell = createShell()
  const el = shell.nodeOps.createElement('input')
  const seen = []
  const vnode = { props: { 'onUpdate:modelValue': value => seen.push(value) } }
  vModelText.created(el, { modifiers: { lazy: true, trim: true, number: true } }, vnode)
  vModelText.mounted(el, { value: '' })
  el.value = ' 42 '
  el.dispatchEvent({ type: 'input' })
  assert.deepEqual(seen, [])
  el.dispatchEvent({ type: 'change' })
  assert.deepEqual(seen, [42])
  vModelText.beforeUnmount(el)
  el.value = ' 43 '
  el.dispatchEvent({ type: 'change' })
  assert.deepEqual(seen, [42])
})

test('Vue key aliases match actual DOM key spellings', () => {
  const { withKeys } = api()
  for (const [modifier, key] of [['up', 'ArrowUp'], ['down', 'ArrowDown'], ['left', 'ArrowLeft'], ['right', 'ArrowRight'], ['esc', 'Escape'], ['space', ' '], ['delete', 'Delete'], ['delete', 'Backspace']]) {
    let called = 0
    const listener = withKeys(() => called++, [modifier])
    listener({ key })
    listener({ key: 'Unidentified' })
    assert.equal(called, 1, `${modifier} must match ${JSON.stringify(key)} exactly once`)
  }
})
