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
// Offscreen notification matrices are proven concurrency-safe (see gpu-process.cjs); no lock.
const runExample = (command, args, options) => runGpuSync(command, args, options, { lock: false })
const root = path.resolve(__dirname, '../../../..')

test('real notification Vue author renders through QuickJS and GPU across placements themes and DPI', async t => {
  const tmp = testTempRoot(root)
  fs.mkdirSync(tmp, { recursive: true })
  const out = fs.mkdtempSync(path.join(tmp, 'notification-e2e-'))
  t.diagnostic(`Notification native evidence=${out}`)
  const result = await esbuild.build({
    absWorkingDir: root,
    stdin: { resolveDir: root, contents: `
      import { mountNative } from './packages/crabpad-sdk/vue-native/runtime/starter-runtime.js'
      import Component from './packages/crabpad-sdk/tests/fixtures/notification.vue'
      mountNative(Component)
      VLINE.notificationProbe = () => JSON.stringify(globalThis.__notificationFixture.snapshot())
    ` },
    outfile: path.join(out, 'notification.cjs'), bundle: true, format: 'cjs', platform: 'neutral', target: 'es2020',
    conditions: ['require', 'default'], mainFields: ['module', 'main'], minify: true, metafile: true,
    define: { 'process.env.NODE_ENV': '"production"', __VUE_OPTIONS_API__: 'true', __VUE_PROD_DEVTOOLS__: 'false', __VUE_PROD_HYDRATION_MISMATCH_DETAILS__: 'false' },
    alias: { vue: plugins.NATIVE_VUE, '@css-render/vue3-ssr': plugins.CSSR_NATIVE },
    nodePaths: [path.join(root, 'ui/node_modules')], plugins: [plugins.nativeVuePlugin, plugins.naiveEsmPlugin, plugins.createVueSfcPlugin()], logLevel: 'silent',
  })
  assert.equal(Object.keys(result.metafile.inputs).some(file => /@vue[\\/]runtime-dom|editor-shim|stores[\\/]documents/.test(file)), false)
  const source = path.join(root, 'packages/crabpad-sdk/tests/fixtures/notification.vue')
  const css = plugins.loadSfcStyle(source, fs.readFileSync(source, 'utf8'), 0)
  assert.equal(css.errors, undefined)
  fs.writeFileSync(path.join(out, 'author.css'), css.contents)
  const target = cargoTestTarget('runtime')
  const env = { ...process.env, CARGO_TARGET_DIR: target, TEMP: tmp, TMP: tmp }
  for (const [name, args] of [
    ['stylec-build', ['build', '--offline', '--locked', '--release', '-p', 'crabpad-stylec']],
    ['example-build', ['build', '--offline', '--locked', '--release', '-p', 'crabpad-runtime', '--example', 'notification']],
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
  const exe = path.join(target, 'release/examples', 'notification' + extension)
  // 300 s: the offscreen matrices no longer hold the gpu-renderer lock, so under four workers
  // they share the GPU with other files; the overlays file already budgets its main run the same way.
  const run = runExample(exe, [path.basename(out)], { cwd: root, env, encoding: 'utf8', timeout: 300000, maxBuffer: 16 * 1024 * 1024 })
  fs.writeFileSync(path.join(out, 'run.log'), `${run.stdout || ''}${run.stderr || ''}`)
  assert.ifError(run.error)
  assert.equal(run.status, 0, run.stderr || run.stdout)
  assert.match(run.stdout, /notification-native: PASS cases=36 Vue\/QuickJS\/native-timeline\/GPU\/placement\/stack\/theme\/cleanup/)
  const nativeRows = []
  for (const dark of [false, true]) for (const placement of ['top', 'bottom', 'top-left', 'top-right', 'bottom-left', 'bottom-right']) for (const dpi of [1, 1.5, 2]) {
    nativeRows.push(`notification-native: PASS placement=${placement} dark=${dark} dpi=${dpi} stack/theme/text/motion/action/close/hover/update/unmount/idle`)
  }
  assert.deepEqual(run.stdout.split(/\r?\n/).filter(line => line.startsWith('notification-native: PASS placement=')), nativeRows)
  for (const [control, reason] of [
    ['--without-motion-transform', /original notification placement transform/],
    ['--without-motion-opacity', /native enter opacity midpoint/],
  ]) {
    const negative = fs.mkdtempSync(path.join(tmp, 'notification-e2e-'))
    for (const file of ['notification.cjs', 'author.tbl']) fs.copyFileSync(path.join(out, file), path.join(negative, file), fs.constants.COPYFILE_EXCL)
    const rejected = runExample(exe, [path.basename(negative), control], { cwd: root, env, encoding: 'utf8', timeout: 30000, maxBuffer: 4 * 1024 * 1024 })
    fs.writeFileSync(path.join(negative, 'run.log'), `${rejected.stdout || ''}${rejected.stderr || ''}`)
    assert.ifError(rejected.error)
    assert.notEqual(rejected.status, 0, `${control} must invalidate the actual GPU/motion matrix`)
    assert.match(rejected.stderr, reason)
    t.diagnostic(`Notification motion negative=${negative} control=${control}`)
  }
  const scrollable = fs.mkdtempSync(path.join(tmp, 'notification-e2e-'))
  for (const file of ['notification.cjs', 'author.tbl']) fs.copyFileSync(path.join(out, file), path.join(scrollable, file), fs.constants.COPYFILE_EXCL)
  const scrolled = runExample(exe, [path.basename(scrollable), '--scrollable'], { cwd: root, env, encoding: 'utf8', timeout: 30000, maxBuffer: 4 * 1024 * 1024 })
  fs.writeFileSync(path.join(scrollable, 'run.log'), `${scrolled.stdout || ''}${scrolled.stderr || ''}`)
  assert.ifError(scrolled.error)
  assert.equal(scrolled.status, 0, scrolled.stderr || scrolled.stdout)
  assert.match(scrolled.stdout, /notification-scrollable: PASS cases=3/)
  t.diagnostic(`Notification scrollable evidence=${scrollable}`)
  const stack = fs.mkdtempSync(path.join(tmp, 'notification-e2e-'))
  for (const file of ['notification.cjs', 'author.tbl']) fs.copyFileSync(path.join(out, file), path.join(stack, file), fs.constants.COPYFILE_EXCL)
  const stacked = runExample(exe, [path.basename(stack), '--stack'], { cwd: root, env, encoding: 'utf8', timeout: 300000, maxBuffer: 4 * 1024 * 1024 })
  fs.writeFileSync(path.join(stack, 'run.log'), `${stacked.stdout || ''}${stacked.stderr || ''}`)
  assert.ifError(stacked.error)
  assert.equal(stacked.status, 0, stacked.stderr || stacked.stdout)
  const stackRows = []
  for (const dark of [false, true]) for (const placement of ['bottom-right', 'bottom-left', 'top-right', 'top-left', 'bottom', 'top']) for (const dpi of [1, 1.5, 2]) {
    stackRows.push(`notification-stack: PASS placement=${placement} dark=${dark} dpi=${dpi} default-scrollable/two-cards/body/footer/GPU/actions/close/cleanup`)
  }
  stackRows.push(`notification-stack: PASS cases=${stackRows.length}`)
  assert.deepEqual(stacked.stdout.split(/\r?\n/).filter(line => line.startsWith('notification-stack:')), stackRows)
  t.diagnostic(`Notification default scrollable stack evidence=${stack}`)
  const overflow = fs.mkdtempSync(path.join(tmp, 'notification-e2e-'))
  for (const file of ['notification.cjs', 'author.tbl']) fs.copyFileSync(path.join(out, file), path.join(overflow, file), fs.constants.COPYFILE_EXCL)
  const overflowed = runExample(exe, [path.basename(overflow), '--overflow'], { cwd:root, env, encoding:'utf8', timeout:180000, maxBuffer:4 * 1024 * 1024 })
  fs.writeFileSync(path.join(overflow, 'run.log'), `${overflowed.stdout || ''}${overflowed.stderr || ''}`)
  assert.ifError(overflowed.error)
  assert.equal(overflowed.status, 0, overflowed.stderr || overflowed.stdout)
  const overflowRows = Array.from({ length:12 }, (_, index) =>
    `notification-overflow: PASS case=${index} dark=${index >= 6} dpi=${[1,1.5,2][index % 3]} width=${Math.floor(index / 3) % 2 ? 360 : 960} wheel/drag/DOMRect/GPU/clamp/actions/cleanup`)
  overflowRows.push('notification-overflow: PASS cases=12')
  assert.deepEqual(overflowed.stdout.split(/\r?\n/).filter(line => line.startsWith('notification-overflow:')), overflowRows)
  t.diagnostic(`Notification overflow evidence=${overflow}`)
  for (const [control, reason] of [
    ['--without-scroll-feedback', /notification (scrollbar drag must reach host offsets|host feedback updates the thumb position)/],
    ['--without-scrollbar-rules', /notification overflow (scroll range|must exceed)|notification visible scrollbar thumb/],
  ]) {
    const negative = fs.mkdtempSync(path.join(tmp, 'notification-e2e-'))
    for (const file of ['notification.cjs','author.tbl']) fs.copyFileSync(path.join(out,file),path.join(negative,file),fs.constants.COPYFILE_EXCL)
    const rejected = runExample(exe,[path.basename(negative),control],{ cwd:root,env,encoding:'utf8',timeout:60000,maxBuffer:4 * 1024 * 1024 })
    fs.writeFileSync(path.join(negative,'run.log'),`${rejected.stdout || ''}${rejected.stderr || ''}`)
    assert.ifError(rejected.error)
    assert.notEqual(rejected.status,0,`${control} must invalidate the same overflow consumer`)
    assert.match(rejected.stderr,reason)
    t.diagnostic(`Notification overflow negative=${negative} control=${control}`)
  }
  const multiline = fs.mkdtempSync(path.join(tmp, 'notification-e2e-'))
  for (const file of ['notification.cjs', 'author.tbl']) fs.copyFileSync(path.join(out, file), path.join(multiline, file), fs.constants.COPYFILE_EXCL)
  const wrapped = spawnSync(exe, [path.basename(multiline), '--multiline'], { cwd: root, env, encoding: 'utf8', timeout: 30000, maxBuffer: 4 * 1024 * 1024 })
  fs.writeFileSync(path.join(multiline, 'run.log'), `${wrapped.stdout || ''}${wrapped.stderr || ''}`)
  assert.ifError(wrapped.error)
  assert.equal(wrapped.status, 0, wrapped.stderr || wrapped.stdout)
  assert.match(wrapped.stdout, /notification-multiline: PASS cases=3/)
  for (const directory of [out, stack, overflow, scrollable, multiline]) {
    assert.deepEqual(fs.readdirSync(directory).filter(file => /\.png$/i.test(file)), [],
      `automated notification regression must not save screenshots: ${directory}`)
  }
  t.diagnostic(`Notification multiline evidence=${multiline}`)
  for (const token of ['../escape', path.join(tmp, 'absolute'), 'notification-e2e-../outside']) {
    const invalid = spawnSync(exe, [token], { cwd: root, env, encoding: 'utf8', timeout: 30000 })
    assert.ifError(invalid.error)
    assert.notEqual(invalid.status, 0)
    assert.match(invalid.stderr, /directory identifier, not a path/)
  }
})
