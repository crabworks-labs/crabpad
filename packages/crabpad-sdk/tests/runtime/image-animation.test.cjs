const { testTempRoot } = require('../helpers/project-temp.cjs')
const test = require('node:test')
const assert = require('node:assert/strict')
const fs = require('node:fs')
const path = require('node:path')
const crypto = require('node:crypto')
const { spawnSync } = require('node:child_process')
const { cargoTestTarget } = require('../helpers/cargo-target.cjs')
const esbuild = require('../../../../ui/node_modules/esbuild')
const plugins = require('../helpers/native-ui-compiler.cjs')
const { runGpuSync } = require('../helpers/gpu-process.cjs')
const root = path.resolve(__dirname, '../../../..')

test('actual Vue animated images advance GPU frames without duplicate loads and pause when hidden', async t => {
  const tmp = testTempRoot(root)
  fs.mkdirSync(tmp, { recursive: true })
  const out = fs.mkdtempSync(path.join(tmp, 'animation-e2e-'))
  t.diagnostic(`Animation evidence=${out}`)
  const built = await esbuild.build({
    absWorkingDir: root,
    stdin: { contents: `
      import { mountNative } from './packages/crabpad-sdk/vue-native/runtime/starter-runtime.js'
      import Component from './packages/crabpad-sdk/tests/fixtures/image-animation.vue'
      mountNative(Component)
      VLINE.animationProbe = () => JSON.stringify(globalThis.__animationFixture.snapshot())
      VLINE.animationCommand = json => globalThis.__animationFixture.command(json)
    `, resolveDir: root },
    outfile: path.join(out, 'images.cjs'), bundle: true, format: 'cjs', platform: 'neutral', target: 'es2020',
    conditions: ['require', 'default'], mainFields: ['module', 'main'], minify: true, metafile: true,
    define: { 'process.env.NODE_ENV': '"production"', __VUE_OPTIONS_API__: 'true', __VUE_PROD_DEVTOOLS__: 'false', __VUE_PROD_HYDRATION_MISMATCH_DETAILS__: 'false' },
    alias: { vue: plugins.NATIVE_VUE, '@css-render/vue3-ssr': plugins.CSSR_NATIVE },
    nodePaths: [path.join(root, 'ui/node_modules')],
    plugins: [plugins.nativeVuePlugin, plugins.naiveEsmPlugin, plugins.createVueSfcPlugin()], logLevel: 'silent',
  })
  assert.equal(Object.keys(built.metafile.inputs).some(file => /@vue[\\/]runtime-dom|editor-shim|stores[\\/]documents/.test(file)), false)
  const target = cargoTestTarget('runtime')
  const env = { ...process.env, CARGO_TARGET_DIR: target, TEMP: tmp, TMP: tmp }
  const compile = spawnSync('cargo', ['build', '--offline', '--locked', '--release', '-p', 'crabpad-runtime', '--example', 'image-animation'], {
    cwd: root, env, encoding: 'utf8', timeout: 600000,
  })
  fs.writeFileSync(path.join(out, 'compile.log'), `${compile.stdout || ''}${compile.stderr || ''}`)
  assert.ifError(compile.error)
  assert.equal(compile.status, 0, compile.stderr || compile.stdout)
  const exe = path.join(target, 'release/examples', process.platform === 'win32' ? 'image-animation.exe' : 'image-animation')
  for (const value of ['../escape', path.join(tmp, 'absolute'), 'animation-e2e-../outside']) {
    const invalid = spawnSync(exe, [value], { cwd: root, env, encoding: 'utf8', timeout: 30000 })
    assert.ifError(invalid.error)
    assert.notEqual(invalid.status, 0)
    assert.match(invalid.stderr, /directory identifier, not a path/)
  }
  const run = runGpuSync(exe, [path.basename(out)], { cwd: root, env, encoding: 'utf8', timeout: 120000 })
  fs.writeFileSync(path.join(out, 'run.log'), `${run.stdout || ''}${run.stderr || ''}`)
  assert.ifError(run.error)
  assert.equal(run.status, 0, run.stderr || run.stdout)
  assert.match(run.stdout, /image-animation: PASS Vue\/QuickJS\/worker\/GIF\/WebP\/GPU\/timeline\/finite\/hidden\/load-once/)
  for (const name of ['frame-0.png', 'frame-50.png', 'frame-100.png', 'frame-150.png', 'frame-1000.png', 'hidden.png', 'resumed.png', 'offscreen-first.png']) {
    assert.ok(fs.statSync(path.join(out, name)).size > 0, `missing animation sample: ${name}`)
  }
  const digest = name => crypto.createHash('sha256').update(fs.readFileSync(path.join(out, name))).digest('hex')
  const before = digest('finite.gif')
  const repeated = runGpuSync(exe, [path.basename(out)], { cwd: root, env, encoding: 'utf8', timeout: 30000 })
  assert.ifError(repeated.error)
  assert.notEqual(repeated.status, 0, 'an existing fixture must not be overwritten')
  assert.equal(digest('finite.gif'), before)
})
