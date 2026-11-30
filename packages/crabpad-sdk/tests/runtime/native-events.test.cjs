const { testTempRoot } = require('../helpers/project-temp.cjs')
const test = require('node:test')
const assert = require('node:assert/strict')
const fs = require('node:fs')
const path = require('node:path')
const { spawnSync } = require('node:child_process')
const { cargoTestTarget } = require('../helpers/cargo-target.cjs')
const esbuild = require('../../../../ui/node_modules/esbuild')
const plugins = require('../helpers/native-ui-compiler.cjs')
const root = path.resolve(__dirname, '../../../..')

test('real QuickJS and Vue preserve native event propagation, model and unmount contracts', async t => {
  const tmp = testTempRoot(root)
  fs.mkdirSync(tmp, { recursive: true })
  const out = fs.mkdtempSync(path.join(tmp, 'native-events-'))
  const bundle = path.join(out, 'events.cjs')
  const built = await esbuild.build({
    absWorkingDir: root,
    stdin: { contents: `
      import { mountNative } from './packages/crabpad-sdk/vue-native/runtime/starter-runtime.js'
      import Component from './packages/crabpad-sdk/tests/fixtures/native-events.vue'
      mountNative(Component)
      VLINE.eventProbe = () => JSON.stringify(globalThis.__nativeEventProbe())
      VLINE.eventAfterUnmount = () => { document.dispatchEvent({ type: 'keydown', key: 'after', bubbles: true }); return '' }
    `, resolveDir: root },
    outfile: bundle, bundle: true, format: 'cjs', platform: 'neutral', target: 'es2020',
    conditions: ['require', 'default'], mainFields: ['module', 'main'], minify: true, metafile: true,
    define: { 'process.env.NODE_ENV': '"production"', __VUE_OPTIONS_API__: 'true', __VUE_PROD_DEVTOOLS__: 'false', __VUE_PROD_HYDRATION_MISMATCH_DETAILS__: 'false' },
    alias: { vue: plugins.NATIVE_VUE, '@css-render/vue3-ssr': plugins.CSSR_NATIVE },
    nodePaths: [path.join(root, 'ui/node_modules')],
    plugins: [plugins.nativeVuePlugin, plugins.naiveEsmPlugin, plugins.createVueSfcPlugin()], logLevel: 'silent',
  })
  assert.equal(Object.keys(built.metafile.inputs).some(file => /@vue[\\/]runtime-dom|editor-shim|stores[\\/]documents/.test(file)), false)
  const target = cargoTestTarget('runtime')
  const env = { ...process.env, CARGO_TARGET_DIR: target, TEMP: tmp, TMP: tmp }
  const compile = spawnSync('cargo', ['build', '--offline', '--locked', '--release', '-p', 'crabpad-runtime', '--example', 'native-events'], {
    cwd: root, env, encoding: 'utf8', timeout: 600000,
  })
  fs.writeFileSync(path.join(out, 'compile.log'), `${compile.stdout || ''}${compile.stderr || ''}`)
  assert.ifError(compile.error)
  assert.equal(compile.status, 0, compile.stderr || compile.stdout)
  const run = spawnSync(path.join(target, 'release/examples', process.platform === 'win32' ? 'native-events.exe' : 'native-events'), [bundle], {
    cwd: root, env, encoding: 'utf8', timeout: 120000,
  })
  fs.writeFileSync(path.join(out, 'run.log'), `${run.stdout || ''}${run.stderr || ''}`)
  t.diagnostic(`Native event evidence=${out}`)
  assert.ifError(run.error)
  assert.equal(run.status, 0, run.stderr || run.stdout)
  assert.match(run.stdout, /native-events: PASS QuickJS\/Vue\/capture\/bubble\/once\/evtd\/IME-model\/unmount/)
})
