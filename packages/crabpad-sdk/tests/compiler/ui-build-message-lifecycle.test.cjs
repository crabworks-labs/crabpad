const { testTempRoot } = require('../helpers/project-temp.cjs')
const test = require('node:test')
const assert = require('node:assert/strict')
const fs = require('node:fs')
const path = require('node:path')
const { spawnSync } = require('node:child_process')
const { cargoTestTarget, selectedTarget } = require('../helpers/cargo-target.cjs')
const { nativeVuePlugin, naiveEsmPlugin, NATIVE_VUE, CSSR_NATIVE, NAIVE_ES_DIR } = require('../helpers/native-ui-compiler.cjs')
const esbuild = require(path.join(__dirname, '../../../../ui/node_modules/esbuild'))

const root = path.resolve(__dirname, '../../../..')
const modulePath = path.join(NAIVE_ES_DIR, 'message/src/MessageEnvironment.mjs')
const original = fs.readFileSync(modulePath, 'utf8')
const importAnchor = 'import { createBlock, defineComponent, onMounted, openBlock, ref } from "vue";'
const timerAnchor = '    let timerId = null;'
const closeAnchor = '      if (onClose) onClose();'

function loader(file) {
  const entries = []
  nativeVuePlugin.setup({ onResolve() {}, onLoad(options, callback) { entries.push({ ...options, callback }) } })
  const matches = entries.filter(entry => entry.filter.test(file))
  assert.equal(matches.length, 1, 'native message cleanup must have one narrowly matched loader')
  return matches[0].callback
}

function fixture(source, run) {
  const tmp = testTempRoot(root)
  fs.mkdirSync(tmp, { recursive: true })
  const dir = fs.mkdtempSync(path.join(tmp, 'message-build-contract-'))
  const file = path.join(dir, 'node_modules/naive-ui/es/message/src/MessageEnvironment.mjs')
  try {
    fs.mkdirSync(path.dirname(file), { recursive: true })
    fs.writeFileSync(file, source, { flag: 'wx' })
    return run(file)
  } finally { fs.rmSync(dir, { recursive: true, force: true }) }
}

test('native message cleanup adapts the installed environment without changing the package', () => {
  const result = loader(modulePath)({ path: modulePath })
  assert.equal(result.errors, undefined)
  assert.equal(result.loader, 'js')
  assert.equal(result.resolveDir, path.dirname(modulePath))
  assert.match(result.contents, /onBeforeUnmount\(\(\) => \{[\s\S]*?window\.clearTimeout\(timerId\);[\s\S]*?timerId = null;/)
  assert.equal(fs.readFileSync(modulePath, 'utf8'), original, 'do not edit installed dependencies')
})

for (const [name, source] of [
  ['missing import anchor', original.replace(importAnchor, importAnchor.replace('onMounted, ', ''))],
  ['duplicate import anchor', `${original}\n${importAnchor}`],
  ['missing timer anchor', original.replace(timerAnchor, '    let timerId;')],
  ['duplicate timer anchor', `${original}\n${timerAnchor}`],
  ['missing close anchor', original.replace(closeAnchor, '      onClose?.();')],
  ['duplicate close anchor', `${original}\n${closeAnchor}`],
]) {
  test(`native message cleanup refuses ${name} instead of silently skipping compatibility`, () => {
    fixture(source, (file) => {
      const result = loader(file)({ path: file })
      assert.equal(result.contents, undefined, 'incompatible dependency source must not compile unpatched')
      assert.equal(result.errors?.length, 1)
      assert.match(result.errors[0].text, /native message cleanup.*anchor/i)
      assert.ok(result.errors[0].text.includes(file))
    })
  })
}

test('native message cleanup does not intercept provider, other environments or browser plugins', () => {
  const entries = []
  nativeVuePlugin.setup({ onResolve() {}, onLoad(options) { entries.push(options) } })
  const message = entries.filter(entry => entry.filter.test(modulePath))
  assert.equal(message.length, 1)
  for (const file of [
    path.join(NAIVE_ES_DIR, 'message/src/MessageProvider.mjs'),
    path.join(NAIVE_ES_DIR, 'notification/src/NotificationEnvironment.mjs'),
    path.join(root, 'ui/src/MessageEnvironment.mjs'),
  ]) assert.equal(message[0].filter.test(file), false, file)
})

test('real QuickJS host executes message deadlines and subtree cleanup from the same author fixture', async (t) => {
  const target = cargoTestTarget('runtime')
  const tmp = testTempRoot(root)
  const env = { ...process.env, CARGO_TARGET_DIR: target, CRABPAD_TEST_TMP: tmp, TEMP: tmp, TMP: tmp }
  fs.mkdirSync(tmp, { recursive: true })
  const out = fs.mkdtempSync(path.join(tmp, 'message-quickjs-'))
  const bundle = path.join(out, 'message.cjs')
  const built = await esbuild.build({
    entryPoints: [path.join(root, 'packages/crabpad-sdk/tests/fixtures/message-lifecycle.js')],
    absWorkingDir: root, outfile: bundle, bundle: true, format: 'cjs',
    platform: 'neutral', conditions: ['require', 'default'], mainFields: ['module', 'main'],
    define: { 'process.env.NODE_ENV': '"production"', __VUE_OPTIONS_API__: 'true', __VUE_PROD_DEVTOOLS__: 'false', __VUE_PROD_HYDRATION_MISMATCH_DETAILS__: 'false' },
    target: 'es2020', minify: true, metafile: true,
    alias: { vue: NATIVE_VUE, '@css-render/vue3-ssr': CSSR_NATIVE },
    nodePaths: [path.join(root, 'ui/node_modules')],
    plugins: [naiveEsmPlugin, nativeVuePlugin], logLevel: 'silent',
  })
  assert.equal(Object.keys(built.metafile.inputs).some(file => file.includes('@vue/runtime-dom')), false)
  const result = spawnSync('cargo', ['build', '--offline', '--locked', '--release', '-p', 'crabpad-runtime', '--example', 'message-lifecycle'], {
    cwd: root, encoding: 'utf8', timeout: 600000, env,
  })
  fs.writeFileSync(path.join(out, 'compile.log'), `${result.stdout || ''}${result.stderr || ''}`)
  assert.ifError(result.error)
  assert.equal(result.status, 0, `${result.stdout || ''}${result.stderr || ''}`)
  const oracle = spawnSync('cargo', ['test', '--offline', '--locked', '--release', '-p', 'crabpad-runtime', '--example', 'message-lifecycle', '--', '--nocapture'], {
    cwd: root, encoding: 'utf8', timeout: 600000, env,
  })
  fs.writeFileSync(path.join(out, 'alpha-oracle.log'), `${oracle.stdout || ''}${oracle.stderr || ''}`)
  assert.ifError(oracle.error)
  assert.equal(oracle.status, 0, oracle.stderr || oracle.stdout)
  const probes = [
    'stacked_shadow_underlay_invalidates_the_old_flat_background_alpha_oracle',
    'message_midpoint_selection_requires_all_original_channels_to_have_started',
    'message_midpoint_missing_channels_fail_before_sampling_stall',
    'message_expired_midpoint_only_rearms_when_the_sample_clock_proves_the_stall',
    'message_midpoint_waits_for_leave_to_and_consumed_layout_before_checking_missing_motion',
  ]
  for (const name of probes) assert.match(oracle.stdout, new RegExp(`${name} \\.\\.\\. ok`))
  assert.match(oracle.stdout, /test result: ok\. \d+ passed; 0 failed;/)
  const exe = path.join(target, 'release/examples', process.platform === 'win32' ? 'message-lifecycle.exe' : 'message-lifecycle')
  // 在场 stylec 成品由 sdk:build 预编并落在所选 target/release（与源码身份绑定的 SDK 测试收据保证），不在用例里重编；缺件必须点名。
  const compiler = path.join(selectedTarget(), 'release', process.platform === 'win32' ? 'crabpad-stylec.exe' : 'crabpad-stylec')
  assert.ok(fs.existsSync(compiler) && fs.statSync(compiler).isFile(), `在场 crabpad-stylec 成品缺失：${compiler}（先跑 npm run sdk:build）`)
  const compilerStat = fs.statSync(compiler)
  fs.writeFileSync(path.join(out, 'stylec-product.txt'), `${compiler}\n${compilerStat.mtime.toISOString()} ${compilerStat.size} bytes\n`)
  const compiled = spawnSync(compiler, [path.join(root, 'packages/crabpad-sdk/tests/fixtures/message-lifecycle.css'), path.join(out, 'author.tbl')], {
    cwd: root, encoding: 'utf8', timeout: 30000, env,
  })
  fs.writeFileSync(path.join(out, 'stylec.log'), `${compiled.stdout || ''}${compiled.stderr || ''}`)
  assert.ifError(compiled.error)
  assert.equal(compiled.status, 0, compiled.stderr || compiled.stdout)
  const run = spawnSync(exe, [bundle], { cwd: root, encoding: 'utf8', timeout: 120000, env })
  fs.writeFileSync(path.join(out, 'run.log'), `${run.stdout || ''}${run.stderr || ''}`)
  t.diagnostic(`${run.stdout || ''}${run.stderr || ''}`.trim())
  t.diagnostic(`message evidence=${out}`)
  assert.ifError(run.error)
  assert.equal(run.status, 0, `${run.stdout || ''}${run.stderr || ''}`)
  assert.match(run.stdout, /message-quickjs: PASS real components\/clock\/host jobs\/cleanup/)

  const matrix = spawnSync(exe, [bundle, '--matrix'], {
    cwd: root, encoding: 'utf8', timeout: 180000, maxBuffer: 16 * 1024 * 1024, env,
  })
  fs.writeFileSync(path.join(out, 'matrix.log'), `${matrix.stdout || ''}${matrix.stderr || ''}`)
  assert.ifError(matrix.error)
  assert.equal(matrix.status, 0, matrix.stderr || matrix.stdout)
  assert.match(matrix.stdout, /message-native: PASS cases=36 original-Vue\/QuickJS\/real-clock\/CSS\/GPU/)
  assert.equal((matrix.stdout.match(/^message-native: PASS placement=/gm) || []).length, 36)
  assert.equal(fs.readdirSync(out).filter(name => /^message-\d+-\d+\.png$/.test(name)).length, 180)
  t.diagnostic(`Message native matrix evidence=${out}`)
  for (const [control, reason] of [
    ['--matrix-without-transform', /message original scale transition|message scale midpoint/],
    ['--matrix-without-opacity', /message original opacity transition|message opacity midpoint/],
  ]) {
    const negative = fs.mkdtempSync(path.join(tmp, 'message-quickjs-'))
    for (const name of ['message.cjs', 'author.tbl']) fs.copyFileSync(path.join(out, name), path.join(negative, name), fs.constants.COPYFILE_EXCL)
    const rejected = spawnSync(exe, [path.join(negative, 'message.cjs'), control], {
      cwd: root, encoding: 'utf8', timeout: 30000, maxBuffer: 4 * 1024 * 1024, env,
    })
    fs.writeFileSync(path.join(negative, 'matrix.log'), `${rejected.stdout || ''}${rejected.stderr || ''}`)
    assert.ifError(rejected.error)
    assert.notEqual(rejected.status, 0, `${control} must invalidate the real message matrix`)
    assert.match(rejected.stderr, reason)
    t.diagnostic(`Message native negative=${negative} control=${control}`)
  }
})
