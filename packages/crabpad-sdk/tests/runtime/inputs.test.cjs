const { testTempRoot } = require('../helpers/project-temp.cjs')
const test = require('node:test')
const assert = require('node:assert/strict')
const fs = require('node:fs')
const path = require('node:path')
const { spawnSync } = require('node:child_process')
const { cargoTestTarget } = require('../helpers/cargo-target.cjs')
const esbuild = require('../../../../ui/node_modules/esbuild')
const plugins = require('../helpers/native-ui-compiler.cjs')
const { runGpuSync } = require('../helpers/gpu-process.cjs')
const root = path.resolve(__dirname, '../../../..')

// 严格 PASS 行账目：6 例（明暗×DPI）× 6 阶段 + 终态行；阶段名与顺序固定，
// 只数数量会把错主题/错 DPI/漏阶段读成绿。
function assertInputsMatrix(stdout, files) {
  const lines = stdout.split(/\r?\n/).filter(line => line.startsWith('inputs-native: PASS '))
  const placements = lines.filter(line => /^inputs-native: PASS case=\d+ phase=\w+ dark=(true|false) dpi=(1|1\.5|2)( .*)?$/.test(line))
  assert.equal(placements.length, 36, `expected 36 per-phase PASS lines, got ${placements.length}: ${lines.join(' | ')}`)
  const phases = ['initial', 'focus', 'typed', 'editing', 'guarded', 'complete']
  const seen = new Set()
  for (const line of placements) {
    const match = /^inputs-native: PASS case=(\d+) phase=(\w+) dark=(true|false) dpi=(1|1\.5|2)(?: .*)?$/.exec(line)
    assert.ok(match, line)
    const [_, caseIndex, phase, dark, dpi] = match
    assert.equal(Number(caseIndex), Math.floor(placements.indexOf(line) / 6), `case order broken: ${line}`)
    assert.equal(phase, phases[placements.indexOf(line) % 6], `phase order broken: ${line}`)
    const key = `${caseIndex}/${phase}`
    assert.ok(!seen.has(key), `duplicate phase: ${key}`)
    seen.add(key)
    assert.equal(dark, Number(caseIndex) >= 3 ? 'true' : 'false', `dark must follow case parity: ${line}`)
  }
  const terminal = lines.find(line => /^inputs-native: PASS cases=6 Vue\/QuickJS\/native-CSS\/GPU\/states$/.test(line))
  assert.ok(terminal, `terminal line missing: ${lines.join(' | ')}`)
  for (const caseIndex of [0, 1, 2, 3, 4, 5]) {
    for (const phase of phases) {
      const name = `inputs-${caseIndex}-${phases.indexOf(phase)}.png`
      assert.ok(files.includes(name), `missing frame ${name}`)
    }
  }
}

test('real NInput Vue author renders focus input editing through QuickJS native CSS across themes and DPI', async t => {
  const tmp = testTempRoot(root)
  fs.mkdirSync(tmp, { recursive: true })
  const out = fs.mkdtempSync(path.join(tmp, 'inputs-e2e-'))
  t.diagnostic(`Inputs native evidence=${out}`)
  const result = await esbuild.build({
    absWorkingDir: root,
    stdin: { resolveDir: root, contents: `
      import { mountNative } from './packages/crabpad-sdk/vue-native/runtime/starter-runtime.js'
      import Component from './packages/crabpad-sdk/tests/fixtures/inputs.vue'
      mountNative(Component)
    ` },
    outfile: path.join(out, 'inputs.cjs'), bundle: true, format: 'cjs', platform: 'neutral', target: 'es2020',
    conditions: ['require', 'default'], mainFields: ['module', 'main'], minify: true, metafile: true,
    define: { 'process.env.NODE_ENV': '"production"', __VUE_OPTIONS_API__: 'true', __VUE_PROD_DEVTOOLS__: 'false', __VUE_PROD_HYDRATION_MISMATCH_DETAILS__: 'false' },
    alias: { vue: plugins.NATIVE_VUE, '@css-render/vue3-ssr': plugins.CSSR_NATIVE },
    nodePaths: [path.join(root, 'ui/node_modules')], plugins: [plugins.nativeVuePlugin, plugins.naiveEsmPlugin, plugins.createVueSfcPlugin()], logLevel: 'silent',
  })
  assert.equal(Object.keys(result.metafile.inputs).some(file => /@vue[\\/]runtime-dom|editor-shim|stores[\\/]documents/.test(file)), false)
  const source = path.join(root, 'packages/crabpad-sdk/tests/fixtures/inputs.vue')
  const css = plugins.loadSfcStyle(source, fs.readFileSync(source, 'utf8'), 0)
  assert.equal(css.errors, undefined)
  fs.writeFileSync(path.join(out, 'author.css'), css.contents)
  const target = cargoTestTarget('runtime')
  const env = { ...process.env, CARGO_TARGET_DIR: target, TEMP: tmp, TMP: tmp }
  for (const [name, args] of [
    ['stylec-build', ['build', '--offline', '--locked', '--release', '-p', 'crabpad-stylec']],
    ['example-build', ['build', '--offline', '--locked', '--release', '-p', 'crabpad-runtime', '--example', 'inputs']],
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
  const exe = path.join(target, 'release/examples', 'inputs' + extension)
  const run = runGpuSync(exe, [path.basename(out)], { cwd: root, env, encoding: 'utf8', timeout: 300000, maxBuffer: 16 * 1024 * 1024 })
  fs.writeFileSync(path.join(out, 'run.log'), `${run.stdout || ''}${run.stderr || ''}`)
  assert.ifError(run.error)
  assert.equal(run.status, 0, run.stderr || run.stdout)
  assertInputsMatrix(run.stdout, fs.readdirSync(out))
  const negative = fs.mkdtempSync(path.join(tmp, 'inputs-e2e-'))
  for (const file of ['inputs.cjs', 'author.tbl']) fs.copyFileSync(path.join(out, file), path.join(negative, file), fs.constants.COPYFILE_EXCL)
  const rejected = runGpuSync(exe, [path.basename(negative), '--without-input-rules'], { cwd: root, env, encoding: 'utf8', timeout: 120000, maxBuffer: 4 * 1024 * 1024 })
  fs.writeFileSync(path.join(negative, 'run.log'), `${rejected.stdout || ''}${rejected.stderr || ''}`)
  assert.ifError(rejected.error)
  assert.notEqual(rejected.status, 0, '--without-input-rules must invalidate the inputs matrix')
  assert.match(rejected.stdout, /inputs-native: negative selector=\S+ removed=[1-9]\d*/)
  t.diagnostic(`Inputs negative=${negative} control=--without-input-rules`)
  for (const token of ['../escape', path.join(tmp, 'absolute'), 'inputs-e2e-../outside']) {
    const invalid = spawnSync(exe, [token], { cwd: root, env, encoding: 'utf8', timeout: 30000 })
    assert.ifError(invalid.error)
    assert.notEqual(invalid.status, 0)
    assert.match(invalid.stderr, /directory identifier, not a path/)
  }
})
