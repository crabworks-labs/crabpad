import test from 'node:test'
import assert from 'node:assert/strict'
import { build } from 'esbuild'
import { createRequire } from 'node:module'
import { dirname, join } from 'node:path'
import { fileURLToPath } from 'node:url'
import { runInNewContext } from 'node:vm'

const require = createRequire(import.meta.url)
const plugins = require('../../tools/lib/ui-build-plugins.cjs')
const root = join(dirname(fileURLToPath(import.meta.url)), '../..')
const built = await build({
  absWorkingDir: root,
  stdin: { resolveDir: root, contents: `
    import { createRenderer, h, nextTick } from 'vue'
    import { createShell, createTap } from './ui/native/components/ops-core.js'
    import { installPreviewTimers } from './ui/native/components/host-shims.js'
    import Author from './backend/tools/fixtures/controls.vue'
    export function mount(dark) {
      const shell = createShell(), timers = installPreviewTimers(shell.onError)
      const renderer = createRenderer({ patchProp: shell.patchProp, ...shell.nodeOps })
      const app = renderer.createApp({ render: () => h(Author, { dark }) })
      app.config.errorHandler = shell.onError
      const root = shell.makeRoot('ROOT')
      app.mount(root)
      return { shell, root, tap: createTap(shell), nextTick, app, timers }
    }
  ` },
  bundle: true, write: false, format: 'cjs', platform: 'neutral', target: 'es2020',
  conditions: ['require', 'default'], mainFields: ['module', 'main'], minify: true, metafile: true,
  define: { 'process.env.NODE_ENV': '"production"', __VUE_OPTIONS_API__: 'true', __VUE_PROD_DEVTOOLS__: 'false', __VUE_PROD_HYDRATION_MISMATCH_DETAILS__: 'false' },
  alias: { vue: plugins.NATIVE_VUE, '@css-render/vue3-ssr': plugins.CSSR_NATIVE },
  nodePaths: [join(root, 'ui/node_modules')],
  plugins: [plugins.nativeVuePlugin, plugins.naiveEsmPlugin, plugins.createVueSfcPlugin()], logLevel: 'silent',
})
assert.equal(Object.keys(built.metafile.inputs).some(file => /@vue[\\/]runtime-dom|editor-shim|stores[\\/]documents/.test(file)), false)

function fixture(dark = false) {
  const module = { exports: {} }, sandbox = { module, exports: module.exports }
  runInNewContext(built.outputFiles[0].text, sandbox, { timeout: 10000 })
  const f = module.exports.mount(dark)
  f.dispose = () => { f.app.unmount(); f.timers.dispose() }
  return f
}
function nodes(root) { return [root, ...(root.__children || []).flatMap(nodes)] }
function probe(f, name) {
  const node = nodes(f.root).find(node => node.getAttribute?.('data-probe') === name)
  assert.ok(node, `missing author probe ${name}`)
  return node
}
const classes = node => String(node.__className || '').split(/\s+/)
const text = node => (node.nodeType === 3 ? node.__text || '' : node.textContent || '') + (node.__children || []).map(text).join('')
async function click(f, node) {
  f.tap(node.__id, JSON.stringify({ type: 'click', x: 10, y: 10 }))
  await f.nextTick()
  assert.equal(f.shell.errs.error, '')
}

test('controls author injects actual Naive light and dark tokens, not only a page class', () => {
  for (const dark of [false, true]) {
    const f = fixture(dark)
    try {
      const card = nodes(f.root).find(node => classes(node).includes('n-card'))
      assert.equal(card.style.getPropertyValue('--n-color'), dark ? 'rgb(24, 24, 28)' : '#fff')
      assert.equal(probe(f, 'check').style.getPropertyValue('--n-color-checked'), dark ? '#63e2b7' : '#18a058')
    } finally { f.dispose() }
  }
})

test('same author button handler increments on plain and primary but not disabled or loading', async () => {
  const f = fixture()
  try {
    await click(f, probe(f, 'counter'))
    assert.equal(text(probe(f, 'counter')), 'plain 1')
    await click(f, probe(f, 'primary'))
    assert.equal(text(probe(f, 'counter')), 'plain 2')
    for (const name of ['disabled', 'loading']) {
      await click(f, probe(f, name))
      assert.equal(text(probe(f, 'counter')), 'plain 2', `${name} must not invoke the shared author handler`)
    }
    await click(f, probe(f, 'stop-loading'))
    assert.equal(classes(probe(f, 'loading')).includes('n-button--loading'), false)
  } finally { f.dispose() }
})

test('real radio caption uses label activation to update the group without author click handlers', async () => {
  const f = fixture()
  try {
    const alpha = probe(f, 'radio-alpha'), beta = probe(f, 'radio-beta')
    assert.equal((beta.__listeners.click || []).length, 0, 'no author label click workaround')
    const caption = nodes(beta).find(node => classes(node).includes('n-radio__label'))
    await click(f, caption)
    assert.equal(classes(alpha).includes('n-radio--checked'), false)
    assert.equal(classes(beta).includes('n-radio--checked'), true)
    const input = nodes(beta).find(node => node.__tag === 'input')
    assert.equal(input.checked, true)
    const dot = nodes(beta).find(node => classes(node).includes('n-radio__dot'))
    const decoration = nodes(dot).find(node => classes(node).includes('n-radio__dot-inner'))
    assert.ok(decoration, 'native builds materialize the upstream before decoration, not a render-time class hack')
    assert.equal(decoration.getAttribute('aria-hidden'), 'true')
    assert.equal((decoration.__listeners.click || []).length, 0, 'decorative dot adds no activation handler')
  } finally { f.dispose() }
})

test('tag close removes only its keyed owner and checkbox and switch retain disabled states', async () => {
  const f = fixture()
  try {
    const one = probe(f, 'tag-One'), two = probe(f, 'tag-Two')
    const close = nodes(one).find(node => classes(node).includes('n-tag__close'))
    await click(f, close)
    assert.equal(nodes(f.root).includes(one), false)
    assert.equal(probe(f, 'tag-Two'), two, 'the remaining keyed tag keeps identity')
    await click(f, probe(f, 'check'))
    assert.equal(classes(probe(f, 'check')).includes('n-checkbox--checked'), true)
    await click(f, probe(f, 'check-disabled'))
    assert.equal(classes(probe(f, 'check-disabled')).includes('n-checkbox--checked'), true)
    await click(f, probe(f, 'switch'))
    assert.equal(classes(probe(f, 'switch')).includes('n-switch--active'), true)
    await click(f, probe(f, 'switch-disabled'))
    assert.equal(classes(probe(f, 'switch-disabled')).includes('n-switch--active'), true)
  } finally { f.dispose() }
})
