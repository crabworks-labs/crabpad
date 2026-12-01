const { testTempRoot } = require('../helpers/project-temp.cjs')
const test = require('node:test')
const assert = require('node:assert/strict')
const fs = require('node:fs')
const path = require('node:path')
const { spawnSync } = require('node:child_process')
const { cargoTestTarget } = require('../helpers/cargo-target.cjs')
const { assertOverlaysMatrix } = require('../helpers/native-matrix.cjs')
const esbuild = require('../../../../ui/node_modules/esbuild')
const plugins = require('../helpers/native-ui-compiler.cjs')
const { runGpuSync } = require('../helpers/gpu-process.cjs')
// Offscreen overlay matrices are proven concurrency-safe (see gpu-process.cjs); no lock.
const runExample = (command, args, options) => runGpuSync(command, args, options, { lock: false })
const root = path.resolve(__dirname, '../../../..')

test('real Modal and Slider Vue author renders stacking, focus, document dragging and keys across themes and DPI', async t => {
  const tmp = testTempRoot(root)
  fs.mkdirSync(tmp, { recursive: true })
  const out = fs.mkdtempSync(path.join(tmp, 'overlays-e2e-'))
  t.diagnostic(`Overlays native evidence=${out}`)
  const result = await esbuild.build({
    absWorkingDir: root,
    stdin: { resolveDir: root, contents: `
      import { mountNative } from './packages/crabpad-sdk/vue-native/runtime/starter-runtime.js'
      import Component from './packages/crabpad-sdk/tests/fixtures/overlays.vue'
      mountNative(Component)
    ` },
    outfile: path.join(out, 'overlays.cjs'), bundle: true, format: 'cjs', platform: 'neutral', target: 'es2020',
    conditions: ['require', 'default'], mainFields: ['module', 'main'], minify: true, metafile: true,
    define: { 'process.env.NODE_ENV': '"production"', __VUE_OPTIONS_API__: 'true', __VUE_PROD_DEVTOOLS__: 'false', __VUE_PROD_HYDRATION_MISMATCH_DETAILS__: 'false' },
    alias: { vue: plugins.NATIVE_VUE, '@css-render/vue3-ssr': plugins.CSSR_NATIVE },
    nodePaths: [path.join(root, 'ui/node_modules')], plugins: [plugins.nativeVuePlugin, plugins.naiveEsmPlugin, plugins.createVueSfcPlugin()], logLevel: 'silent',
  })
  assert.equal(Object.keys(result.metafile.inputs).some(file => /@vue[\\/]runtime-dom|editor-shim|stores[\\/]documents/.test(file)), false)
  fs.writeFileSync(path.join(out, 'metafile.json'), JSON.stringify(result.metafile, null, 2) + '\n')
  const source = path.join(root, 'packages/crabpad-sdk/tests/fixtures/overlays.vue')
  const css = plugins.loadSfcStyle(source, fs.readFileSync(source, 'utf8'), 0)
  assert.equal(css.errors, undefined)
  fs.writeFileSync(path.join(out, 'author.css'), css.contents)
  const target = cargoTestTarget('runtime')
  const env = { ...process.env, CARGO_TARGET_DIR: target, TEMP: tmp, TMP: tmp }
  for (const [name, args] of [
    ['stylec-build', ['build', '--offline', '--locked', '--release', '-p', 'crabpad-stylec']],
    ['example-build', ['build', '--offline', '--locked', '--release', '-p', 'crabpad-runtime', '--example', 'overlays']],
  ]) {
    const build = spawnSync('cargo', args, { cwd: root, env, encoding: 'utf8', timeout: 600000 })
    fs.writeFileSync(path.join(out, name + '.log'), `${build.stdout || ''}${build.stderr || ''}`)
    assert.ifError(build.error)
    assert.equal(build.status, 0, build.stderr || build.stdout)
  }
  const extension = process.platform === 'win32' ? '.exe' : ''
  const compiler = path.join(target, 'release', 'crabpad-stylec' + extension)
  const compiled = spawnSync(compiler, [path.join(out, 'author.css'), path.join(out, 'author.tbl')], { cwd: root, env, encoding: 'utf8', timeout: 30000 })
  fs.writeFileSync(path.join(out, 'stylec.log'), `${compiled.stdout || ''}${compiled.stderr || ''}`)
  assert.ifError(compiled.error)
  assert.equal(compiled.status, 0, compiled.stderr || compiled.stdout)
  const exe = path.join(target, 'release/examples', 'overlays' + extension)
  const drag = fs.mkdtempSync(path.join(tmp, 'overlays-e2e-'))
  for (const file of ['overlays.cjs', 'author.tbl']) fs.copyFileSync(path.join(out, file), path.join(drag, file), fs.constants.COPYFILE_EXCL)
  const dragged = runExample(exe, [path.basename(drag), '--slider-drag'], { cwd: root, env, encoding: 'utf8', timeout: 180000, maxBuffer: 8 * 1024 * 1024 })
  fs.writeFileSync(path.join(drag, 'run.log'), `${dragged.stdout || ''}${dragged.stderr || ''}`)
  t.diagnostic(`Slider continuous drag evidence=${drag}`)
  assert.ifError(dragged.error)
  assert.equal(dragged.status, 0, dragged.stderr || dragged.stdout)
  const dragRows = Array.from({ length: 6 }, (_, index) => `slider-drag-native: PASS case=${index} dark=${index >= 3} dpi=${[1, 1.5, 2][index % 3]} continuous/value/handle/tooltip/owner/GPU/release`)
  dragRows.push(`slider-drag-native: PASS cases=${dragRows.length}`)
  assert.deepEqual(dragged.stdout.split(/\r?\n/).filter(line => line.startsWith('slider-drag-native:')), dragRows)
  const run = runExample(exe, [path.basename(out)], { cwd: root, env, encoding: 'utf8', timeout: 300000, maxBuffer: 16 * 1024 * 1024 })
  fs.writeFileSync(path.join(out, 'run.log'), `${run.stdout || ''}${run.stderr || ''}`)
  assert.ifError(run.error)
  assert.equal(run.status, 0, run.stderr || run.stdout)
  assertOverlaysMatrix(run.stdout, fs.readdirSync(out))
  for (const [control, failure] of [
    ['--without-modal-rules', /overlays modal (body text|card (?:GPU )?background|teleported wrapper|mask viewport)/],
    ['--without-slider-rules', /overlays (slider (rail width|fill tracks the value)|rail click sets the nearest value)/],
  ]) {
    const negative = fs.mkdtempSync(path.join(tmp, 'overlays-e2e-'))
    for (const file of ['overlays.cjs', 'author.tbl']) fs.copyFileSync(path.join(out, file), path.join(negative, file), fs.constants.COPYFILE_EXCL)
    const rejected = runExample(exe, [path.basename(negative), control], { cwd: root, env, encoding: 'utf8', timeout: 120000, maxBuffer: 4 * 1024 * 1024 })
    fs.writeFileSync(path.join(negative, 'run.log'), `${rejected.stdout || ''}${rejected.stderr || ''}`)
    assert.ifError(rejected.error)
    assert.notEqual(rejected.status, 0, `${control} must invalidate the overlays matrix`)
    assert.match(rejected.stdout, /overlays-native: negative selector=\S+ removed=[1-9]\d*/)
    assert.match(rejected.stderr, failure)
    t.diagnostic(`Overlays negative=${negative} control=${control}`)
  }
  for (const token of ['../escape', path.join(tmp, 'absolute'), 'overlays-e2e-../outside']) {
    const invalid = spawnSync(exe, [token], { cwd: root, env, encoding: 'utf8', timeout: 30000 })
    assert.ifError(invalid.error)
    assert.notEqual(invalid.status, 0)
    assert.match(invalid.stderr, /directory identifier, not a path/)
  }
})
