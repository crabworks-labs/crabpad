const test = require('node:test')
const assert = require('node:assert/strict')
const fs = require('node:fs')
const path = require('node:path')
const { spawnSync } = require('node:child_process')
const { cargoTestTarget, selectedTarget } = require('../helpers/cargo-target.cjs')
const root = path.resolve(__dirname, '../../../..')
const esbuild = require(path.join(root, 'ui/node_modules/esbuild'))
const { nativeVuePlugin, naiveEsmPlugin, NATIVE_VUE, CSSR_NATIVE } = require('../helpers/native-ui-compiler.cjs')

test('real Vue Fragment anchors do not allocate native grid cells across keyed updates', async t => {
  const target = cargoTestTarget('runtime')
  const tmp = path.join(selectedTarget(), 'tmp')
  fs.mkdirSync(tmp, { recursive: true })
  const out = fs.mkdtempSync(path.join(tmp, 'fragment-layout-'))
  const bundle = path.join(out, 'fragment.cjs')
  const built = await esbuild.build({
    entryPoints: [path.join(root, 'packages/crabpad-sdk/tests/fixtures/fragment-layout.js')], outfile: bundle,
    absWorkingDir: root, bundle: true, format: 'cjs', platform: 'neutral',
    conditions: ['require', 'default'], mainFields: ['module', 'main'],
    define: { 'process.env.NODE_ENV': '"production"', __VUE_OPTIONS_API__: 'true', __VUE_PROD_DEVTOOLS__: 'false', __VUE_PROD_HYDRATION_MISMATCH_DETAILS__: 'false' },
    alias: { vue: NATIVE_VUE, '@css-render/vue3-ssr': CSSR_NATIVE },
    nodePaths: [path.join(root, 'ui/node_modules')], plugins: [naiveEsmPlugin, nativeVuePlugin],
    target: 'es2020', minify: true, metafile: true, logLevel: 'silent',
  })
  assert.equal(Object.keys(built.metafile.inputs).some(name => /@vue[\\/]runtime-dom|editor-shim/.test(name)), false)
  const env = { ...process.env, CARGO_TARGET_DIR: target, TEMP: tmp, TMP: tmp }
  const compiled = spawnSync('cargo', ['build', '--offline', '--locked', '--release', '-p', 'crabpad-runtime', '--example', 'fragment-layout'], {
    cwd: root, env, encoding: 'utf8', timeout: 180000,
  })
  fs.writeFileSync(path.join(out, 'build.log'), `${compiled.stdout || ''}${compiled.stderr || ''}`)
  assert.ifError(compiled.error)
  assert.equal(compiled.status, 0, compiled.stderr || compiled.stdout)
  const exe = path.join(target, 'release/examples', process.platform === 'win32' ? 'fragment-layout.exe' : 'fragment-layout')
  const run = spawnSync(exe, [bundle], { cwd: out, env, encoding: 'utf8', timeout: 120000 })
  fs.writeFileSync(path.join(out, 'run.log'), `${run.stdout || ''}${run.stderr || ''}`)
  t.diagnostic(`Real Vue Fragment evidence=${out}`)
  assert.ifError(run.error)
  assert.equal(run.status, 0, run.stderr || run.stdout)
  assert.match(run.stdout, /fragment-layout: PASS real-Vue\/QuickJS\/anchors\/grid\/reorder\/remove\/reinsert\/DPI1,1.5,2/)
})
