import assert from 'node:assert/strict'
import { test } from 'node:test'
import { createRequire } from 'node:module'
import { join } from 'node:path'
import { runInNewContext } from 'node:vm'

const require = createRequire(new URL('../../../../ui/package.json', import.meta.url))
const { build, transformSync } = require('esbuild')
const compiler = require('@vue/compiler-sfc')
const { devIdentity } = createRequire(import.meta.url)('../../project/scaffold-dev.cjs')
const { NATIVE_VUE, nativeVuePlugin, createVueSfcPlugin, hash } = createRequire(import.meta.url)('../helpers/native-ui-compiler.cjs')
const ui = join(import.meta.dirname, '../../../../ui')
const file = join(ui, 'Details.vue')
const source = detail => `<script setup>
import { ref } from 'vue'
const open = ref(false), count = ref(0), item = ref(null)
function expand() { open.value = true; count.value++ }
</script>
<template><section><button @click="expand">Expand</button><p v-if="open">${detail}</p></section></template>`
const initial = source('Details: {{ count }}')
const revision = text => devIdentity([file], ui, compiler, hash, () => text, transformSync)

test('correcting a live-only template error preserves the expanded detail and counter', async () => {
  const built = await build({
    stdin: { contents: `import {mountNative} from '../packages/crabpad-sdk/vue-native/runtime/starter-runtime.js'
      import Details from 'fixture:details'; mountNative(Details)`, resolveDir: ui },
    bundle: true, write: false, format: 'cjs', platform: 'neutral', target: 'es2020',
    define: { 'process.env.NODE_ENV': '"development"', __VUE_OPTIONS_API__: 'true', __VUE_PROD_DEVTOOLS__: 'false', __VUE_PROD_HYDRATION_MISMATCH_DETAILS__: 'false' },
    alias: { vue: NATIVE_VUE }, nodePaths: [join(ui, 'node_modules')],
    plugins: [nativeVuePlugin, { name: 'inline-author', setup(b) {
      b.onResolve({ filter: /^fixture:details$/ }, () => ({ path: file }))
    } }, createVueSfcPlugin({ nativeDev: true, readSource: () => initial })],
  })
  const mount = () => {
    const sandbox = {}
    runInNewContext(built.outputFiles[0].text, sandbox)
    const runtime = sandbox.VLINE
    runtime.mount('', '{}')
    const button = ops => Number(ops.split('\x1e').map(op => op.split('\x1f')).find(([op,, tag]) => op === 'c' && tag === 'button')[1])
    return { runtime, button, tick: sandbox.__crabpadVue.nextTick }
  }
  const bad = revision(source('{{ item.label }}'))
  const fixed = revision(source('Repaired: {{ count }}'))
  assert.equal(revision(initial).scriptHash, bad.scriptHash)
  assert.equal(bad.scriptHash, fixed.scriptHash)
  const cold = mount().runtime
  cold.devPatch(JSON.stringify(bad.patches))
  assert.equal(JSON.parse(cold.diag()).error, '', 'the invalid expression is not evaluated in a collapsed detail')
  cold.unmount()

  const { runtime, button, tick } = mount()
  try {
    runtime.input(JSON.stringify({ id: button(runtime.take()), type: 'click' }))
    await tick()
    assert.match(runtime.take(), /Details: 1/)
    runtime.devPatch(JSON.stringify(bad.patches))
    await tick()
    assert.match(JSON.parse(runtime.diag()).error, /label/, 'the broken revision must still be rejected')
    runtime.take()
    runtime.devPatch(JSON.stringify(fixed.patches))
    await tick()
    const recovered = runtime.take()
    assert.match(recovered, /Repaired: 1/, 'same live instance kept its open detail and count')
    assert.equal(JSON.parse(runtime.diag()).error, '', 'the corrected revision must not inherit the old error')
    runtime.input(JSON.stringify({ id: button(recovered), type: 'click' }))
    await tick()
    assert.match(runtime.take(), /Repaired: 2/)
  } finally { runtime.unmount() }
})
