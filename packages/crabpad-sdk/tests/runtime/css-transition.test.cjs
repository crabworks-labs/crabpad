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

test('real Vue scoped CSS transitions share GPU midpoint, geometry, events and idle deadlines', async t => {
  const tmp = testTempRoot(root)
  fs.mkdirSync(tmp, { recursive: true })
  const out = fs.mkdtempSync(path.join(tmp, 'transition-e2e-'))
  t.diagnostic(`CSS transition evidence=${out}`)
  const built = await esbuild.build({
    absWorkingDir: root,
    stdin: { contents: `
      import { mountNative } from './packages/crabpad-sdk/vue-native/runtime/starter-runtime.js'
      import Component from './packages/crabpad-sdk/tests/fixtures/css-transition.vue'
      mountNative(Component)
      VLINE.transitionProbe = () => JSON.stringify(globalThis.__transitionFixture.snapshot())
      VLINE.transitionCommand = json => globalThis.__transitionFixture.command(json)
      VLINE.transitionRects = () => JSON.stringify(globalThis.__transitionFixture.rects())
    `, resolveDir: root },
    outfile: path.join(out, 'transition.cjs'), bundle: true, format: 'cjs', platform: 'neutral', target: 'es2020',
    conditions: ['require', 'default'], mainFields: ['module', 'main'], minify: true, metafile: true,
    define: { 'process.env.NODE_ENV': '"production"', __VUE_OPTIONS_API__: 'true', __VUE_PROD_DEVTOOLS__: 'false', __VUE_PROD_HYDRATION_MISMATCH_DETAILS__: 'false' },
    alias: { vue: plugins.NATIVE_VUE, '@css-render/vue3-ssr': plugins.CSSR_NATIVE },
    nodePaths: [path.join(root, 'ui/node_modules')],
    plugins: [plugins.nativeVuePlugin, plugins.naiveEsmPlugin, plugins.createVueSfcPlugin()], logLevel: 'silent',
  })
  assert.equal(Object.keys(built.metafile.inputs).some(file => /@vue[\\/]runtime-dom|editor-shim|stores[\\/]documents/.test(file)), false)
  const component = path.join(root, 'packages/crabpad-sdk/tests/fixtures/css-transition.vue')
  const css = plugins.loadSfcStyle(component, fs.readFileSync(component, 'utf8'), 0)
  assert.equal(css.errors, undefined)
  fs.writeFileSync(path.join(out, 'author.css'), css.contents)
  const target = cargoTestTarget('runtime')
  const env = { ...process.env, CARGO_TARGET_DIR: target, TEMP: tmp, TMP: tmp }
  for (const [name, args] of [
    ['stylec-build', ['build', '--offline', '--locked', '--release', '-p', 'crabpad-stylec']],
    ['example-build', ['build', '--offline', '--locked', '--release', '-p', 'crabpad-runtime', '--example', 'css-transition']],
  ]) {
    const result = spawnSync('cargo', args, { cwd: root, env, encoding: 'utf8', timeout: 600000 })
    fs.writeFileSync(path.join(out, name + '.log'), `${result.stdout || ''}${result.stderr || ''}`)
    assert.ifError(result.error)
    assert.equal(result.status, 0, result.stderr || result.stdout)
  }
  const extension = process.platform === 'win32' ? '.exe' : ''
  const compiler = path.join(target, 'release', 'crabpad-stylec' + extension)
  const compiled = spawnSync(compiler, [path.join(out, 'author.css'), path.join(out, 'author.tbl')], { cwd: root, env, encoding: 'utf8', timeout: 30000 })
  fs.writeFileSync(path.join(out, 'stylec.log'), `${compiled.stdout || ''}${compiled.stderr || ''}`)
  assert.ifError(compiled.error)
  assert.equal(compiled.status, 0, compiled.stderr || compiled.stdout)
  const exe = path.join(target, 'release/examples', 'css-transition' + extension)
  const run = runGpuSync(exe, [path.basename(out)], { cwd: root, env, encoding: 'utf8', timeout: 120000 })
  fs.writeFileSync(path.join(out, 'run.log'), `${run.stdout || ''}${run.stderr || ''}`)
  assert.ifError(run.error)
  assert.equal(run.status, 0, run.stderr || run.stdout)
  assert.match(run.stdout, /css-transition: PASS Vue\/QuickJS\/SFC\/scoped-CSS\/GPU\/DPI\/midpoint\/DOMRect\/hit\/events\/keyframes\/reverse\/idle/)
  for (let dpi = 1; dpi <= 3; dpi++) for (let frame = 0; frame <= 7; frame++) {
    assert.ok(fs.statSync(path.join(out, `frame-${frame}-dpi-${dpi}.png`)).size > 0)
  }
  const digest = () => crypto.createHash('sha256').update(fs.readFileSync(path.join(out, 'frame-0-dpi-1.png'))).digest('hex')
  const before = digest()
  const repeated = runGpuSync(exe, [path.basename(out)], { cwd: root, env, encoding: 'utf8', timeout: 30000 })
  assert.ifError(repeated.error)
  assert.notEqual(repeated.status, 0, 'the fixture cannot overwrite evidence')
  assert.equal(digest(), before)
  for (const token of ['../escape', path.join(tmp, 'absolute'), 'transition-e2e-../outside']) {
    const invalid = spawnSync(exe, [token], { cwd: root, env, encoding: 'utf8', timeout: 30000 })
    assert.ifError(invalid.error)
    assert.notEqual(invalid.status, 0)
    assert.match(invalid.stderr, /directory identifier, not a path/)
  }
})
