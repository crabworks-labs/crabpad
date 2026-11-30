const { testTempRoot } = require('../helpers/project-temp.cjs')
const test = require('node:test')
const assert = require('node:assert/strict')
const fs = require('node:fs')
const path = require('node:path')
const crypto = require('node:crypto')
const { spawnSync } = require('node:child_process')
const { runGpuSync } = require('../helpers/gpu-process.cjs')
const esbuild = require('../../../../ui/node_modules/esbuild')
const plugins = require('../helpers/native-ui-compiler.cjs')
const { cargoTestTarget } = require('../helpers/cargo-target.cjs')
const root = path.resolve(__dirname, '../../../..')
const digest = bytes => crypto.createHash('sha256').update(bytes).digest('hex')

test('ordinary scoped Vue author consumes native static selection and asynchronous file capabilities in real QuickJS', async t => {
  const temporary = testTempRoot(root)
  fs.mkdirSync(temporary, { recursive: true })
  const reservation = path.join(temporary, 'native-file-author-fixture.lock')
  const lock = fs.openSync(reservation, 'wx')
  t.after(() => { fs.closeSync(lock); fs.unlinkSync(reservation) })
  const directory = path.join(temporary, 'native-file-author-fixture')
  if (fs.existsSync(directory)) {
    const stat = fs.lstatSync(directory)
    assert.equal(stat.isDirectory() && !stat.isSymbolicLink(), true, 'the prior fixture must be a plain directory')
    const prior = path.join(temporary, `native-file-author-prior-${crypto.randomUUID()}`)
    fs.renameSync(directory, prior)
    t.diagnostic(`Preserved prior fixture=${prior}; the new run builds every input afresh`)
  }
  fs.mkdirSync(path.join(directory, 'fixtures'), { recursive: true })
  fs.writeFileSync(path.join(directory, 'fixtures/drop.txt'), 'Hi 会议', { flag: 'wx' })
  fs.writeFileSync(path.join(directory, 'fixtures/second.txt'), 'second snapshot', { flag: 'wx' })
  const author = path.join(directory, 'Author.vue')
  fs.writeFileSync(author, `<script setup>
import { ref, onMounted, onUnmounted } from 'vue'
const text=ref(''), bytes=ref(0), names=ref([]), errors=ref([])
let path=false
function selectionChanged() {}
onMounted(()=>document.addEventListener('selectionchange',selectionChanged))
onUnmounted(()=>document.removeEventListener('selectionchange',selectionChanged))
async function dropped(event) {
  try {
    const file=event.dataTransfer.files[0]
    names.value=[file.name]
    path='path' in file
    const [content, buffer]=await Promise.all([file.text(),file.arrayBuffer()])
    text.value=content
    bytes.value=buffer.byteLength
  } catch(error) { errors.value.push(error.message) }
}
globalThis.__fileAuthorProbe=()=>({text:text.value,bytes:bytes.value,names:names.value,path,errors:errors.value,selection:String(document.getSelection())})
</script>
<template><main><div data-test="drop-zone" @dragover.prevent @drop.prevent="dropped">Author drop zone</div><p>{{text}} bytes={{bytes}}</p></main></template>
<style scoped>main{padding:20px;display:flex;flex-direction:column;gap:12px;} [data-test="drop-zone"]{display:block;width:240px;height:50px;user-select:all;border:2px solid blue;} p{display:block;width:300px;user-select:text;color:#111;}</style>`, { flag: 'wx' })
  const generation = `native-file-${crypto.randomUUID()}`
  const bundle = path.join(directory, 'app.cjs')
  const built = await esbuild.build({
    absWorkingDir: root, stdin: { contents: `
import { mountNative } from './packages/crabpad-sdk/vue-native/runtime/starter-runtime.js'
import Author from ${JSON.stringify(author)}
mountNative(Author)
VLINE.probe=()=>JSON.stringify(globalThis.__fileAuthorProbe())
VLINE.selectionAfter=()=>String(document.getSelection())
`, resolveDir: root },
    outfile: bundle, bundle: true, format: 'cjs', platform: 'neutral', target: 'es2020', minify: true, metafile: true,
    conditions: ['require', 'default'], mainFields: ['module', 'main'],
    banner: { js: `/*! crabpad-build-id: ${generation} */` },
    define: { 'process.env.NODE_ENV': '"production"', __VUE_OPTIONS_API__: 'true', __VUE_PROD_DEVTOOLS__: 'false', __VUE_PROD_HYDRATION_MISMATCH_DETAILS__: 'false' },
    alias: { vue: plugins.NATIVE_VUE, '@css-render/vue3-ssr': plugins.CSSR_NATIVE },
    nodePaths: [path.join(root, 'ui/node_modules')], plugins: [plugins.nativeVuePlugin, plugins.naiveEsmPlugin, plugins.createVueSfcPlugin()], logLevel: 'silent',
  })
  assert.equal(Object.keys(built.metafile.inputs).some(file => /@vue[\\/]runtime-dom|editor-shim|stores[\\/]documents/.test(file)), false)
  const lifecycle = path.join(root, 'packages/crabpad-sdk/tests/fixtures/native-file-drop.vue')
  const lifecycleBuilt = await esbuild.build({
    absWorkingDir: root, stdin: { contents: `
import { mountNative } from './packages/crabpad-sdk/vue-native/runtime/starter-runtime.js'
import Author from ${JSON.stringify(lifecycle)}
mountNative(Author)
VLINE.fileProbe=()=>JSON.stringify(globalThis.__nativeFileProbe())
`, resolveDir: root },
    outfile: path.join(directory, 'lifecycle.cjs'), bundle: true, format: 'cjs', platform: 'neutral', target: 'es2020', minify: true, metafile: true,
    conditions: ['require', 'default'], mainFields: ['module', 'main'],
    define: { 'process.env.NODE_ENV': '"production"', __VUE_OPTIONS_API__: 'true', __VUE_PROD_DEVTOOLS__: 'false', __VUE_PROD_HYDRATION_MISMATCH_DETAILS__: 'false' },
    alias: { vue: plugins.NATIVE_VUE, '@css-render/vue3-ssr': plugins.CSSR_NATIVE },
    nodePaths: [path.join(root, 'ui/node_modules')], plugins: [plugins.nativeVuePlugin, plugins.createVueSfcPlugin()], logLevel: 'silent',
  })
  assert.equal(Object.keys(lifecycleBuilt.metafile.inputs).some(file => /@vue[\\/]runtime-dom|editor-shim|stores[\\/]documents/.test(file)), false)
  const picker = path.join(root, 'packages/crabpad-sdk/tests/fixtures/native-file-picker.vue')
  const pickerBuilt = await esbuild.build({
    absWorkingDir: root, stdin: { contents: `
import { mountNative } from './packages/crabpad-sdk/vue-native/runtime/starter-runtime.js'
import Author from ${JSON.stringify(picker)}
mountNative(Author)
VLINE.pickerProbe=()=>JSON.stringify(globalThis.__nativePickerProbe())
`, resolveDir: root },
    outfile: path.join(directory, 'picker.cjs'), bundle: true, format: 'cjs', platform: 'neutral', target: 'es2020', minify: true, metafile: true,
    conditions: ['require', 'default'], mainFields: ['module', 'main'],
    define: { 'process.env.NODE_ENV': '"production"', __VUE_OPTIONS_API__: 'true', __VUE_PROD_DEVTOOLS__: 'false', __VUE_PROD_HYDRATION_MISMATCH_DETAILS__: 'false' },
    alias: { vue: plugins.NATIVE_VUE }, nodePaths: [path.join(root, 'ui/node_modules')],
    plugins: [plugins.nativeVuePlugin, plugins.createVueSfcPlugin()], logLevel: 'silent',
  })
  assert.equal(Object.keys(pickerBuilt.metafile.inputs).some(file => /@vue[\\/]runtime-dom|editor-shim|stores[\\/]documents/.test(file)), false)
  const pickerStyle = plugins.loadSfcStyle(picker, fs.readFileSync(picker, 'utf8'), 0)
  assert.equal(pickerStyle.errors, undefined)
  fs.writeFileSync(path.join(directory, 'picker.css'), pickerStyle.contents, { flag: 'wx' })
  fs.writeFileSync(path.join(directory, 'fixtures/picked.txt'), 'Picked 会议', { flag: 'wx' })
  fs.writeFileSync(path.join(directory, 'fixtures/picked-second.md'), 'picked second snapshot', { flag: 'wx' })
  const lifecycleStyle = plugins.loadSfcStyle(lifecycle, fs.readFileSync(lifecycle, 'utf8'), 0)
  assert.equal(lifecycleStyle.errors, undefined)
  fs.writeFileSync(path.join(directory, 'lifecycle.css'), lifecycleStyle.contents, { flag: 'wx' })
  const style = plugins.loadSfcStyle(author, fs.readFileSync(author, 'utf8'), 0)
  assert.equal(style.errors, undefined)
  fs.writeFileSync(path.join(directory, 'author.css'), style.contents, { flag: 'wx' })
  const target = cargoTestTarget('runtime')
  const env = { ...process.env, CARGO_TARGET_DIR: target, TEMP: testTempRoot(root), TMP: testTempRoot(root) }
  const compile = spawnSync('cargo', ['build', '--offline', '--locked', '--release', '-p', 'crabpad-runtime', '--example', 'native-file-author', '-p', 'crabpad-stylec', '--bin', 'crabpad-stylec'], {
    cwd: root, env, encoding: 'utf8', timeout: 600000,
  })
  fs.writeFileSync(path.join(directory, 'compile.log'), `${compile.stdout || ''}${compile.stderr || ''}`, { flag: 'wx' })
  assert.ifError(compile.error)
  assert.equal(compile.status, 0, compile.stderr || compile.stdout)
  const suffix = process.platform === 'win32' ? '.exe' : ''
  const styles = spawnSync(path.join(target, `release/crabpad-stylec${suffix}`), [path.join(directory, 'author.css'), path.join(directory, 'author.tbl')], {
    cwd: root, env, encoding: 'utf8', timeout: 120000,
  })
  assert.ifError(styles.error)
  assert.equal(styles.status, 0, styles.stderr || styles.stdout)
  const lifecycleStyles = spawnSync(path.join(target, `release/crabpad-stylec${suffix}`), [path.join(directory, 'lifecycle.css'), path.join(directory, 'lifecycle.tbl')], {
    cwd: root, env, encoding: 'utf8', timeout: 120000,
  })
  assert.ifError(lifecycleStyles.error)
  assert.equal(lifecycleStyles.status, 0, lifecycleStyles.stderr || lifecycleStyles.stdout)
  const pickerStyles = spawnSync(path.join(target, `release/crabpad-stylec${suffix}`), [path.join(directory, 'picker.css'), path.join(directory, 'picker.tbl')], {
    cwd: root, env, encoding: 'utf8', timeout: 120000,
  })
  assert.ifError(pickerStyles.error)
  assert.equal(pickerStyles.status, 0, pickerStyles.stderr || pickerStyles.stdout)
  fs.writeFileSync(path.join(directory, 'components.tbl'), '', { flag: 'wx' })
  fs.writeFileSync(path.join(directory, 'build-id.txt'), `${generation}\n`, { flag: 'wx' })
  fs.mkdirSync(path.join(directory, 'fonts'))
  for (const name of ['NotoSansSC-Regular.ttf', 'NotoSansSC-Bold.ttf', 'OFL.txt']) {
    fs.copyFileSync(path.join(root, 'assets/fonts', name), path.join(directory, 'fonts', name), fs.constants.COPYFILE_EXCL)
  }
  const names = ['app.cjs', 'author.tbl', 'components.tbl', 'build-id.txt', 'fixtures/drop.txt', 'fixtures/second.txt',
    'lifecycle.cjs', 'lifecycle.tbl', 'picker.cjs', 'picker.tbl', 'fixtures/picked.txt', 'fixtures/picked-second.md',
    'fonts/NotoSansSC-Regular.ttf', 'fonts/NotoSansSC-Bold.ttf', 'fonts/OFL.txt']
  const manifest = { buildId: generation, runtimeAbi: 1, styleAbi: 2, assets: names.map(file => {
    const bytes = fs.readFileSync(path.join(directory, file))
    return { path: file, size: bytes.length, sha256: digest(bytes) }
  }) }
  fs.writeFileSync(path.join(directory, 'assets.manifest.json'), JSON.stringify(manifest, null, 2), { flag: 'wx' })
  const pickerDirectory = path.join(temporary, 'native-file-picker-author-fixture')
  if (fs.existsSync(pickerDirectory)) {
    const stat = fs.lstatSync(pickerDirectory)
    assert.equal(stat.isDirectory() && !stat.isSymbolicLink(), true)
    const prior = path.join(temporary, `native-file-picker-author-prior-${crypto.randomUUID()}`)
    fs.renameSync(pickerDirectory, prior)
    t.diagnostic(`Preserved prior picker fixture=${prior}`)
  }
  fs.mkdirSync(pickerDirectory)
  for (const file of ['assets.manifest.json', ...names]) {
    const destination = path.join(pickerDirectory, file)
    fs.mkdirSync(path.dirname(destination), { recursive: true })
    fs.copyFileSync(path.join(directory, file), destination, fs.constants.COPYFILE_EXCL)
  }
  const run = spawnSync(path.join(target, `release/examples/native-file-author${suffix}`), [], { cwd: root, env, encoding: 'utf8', timeout: 120000 })
  fs.writeFileSync(path.join(directory, 'run.log'), `${run.stdout || ''}${run.stderr || ''}`, { flag: 'wx' })
  t.diagnostic(`Real QuickJS file/selection author evidence=${directory}; no live OS drag acceptance claimed`)
  assert.ifError(run.error)
  assert.equal(run.status, 0, run.stderr || run.stdout)
  assert.match(run.stdout, /native-file-author: PASS QuickJS\/Vue\/scoped-CSS\/selection\/dragover\/drop\/two-reads\/snapshot\/unmount/)
  const lifecycleRun = runGpuSync('cargo', ['test', '--offline', '--locked', '--release', '-p', 'crabpad-runtime', '--bin', 'crabpad-native',
    'file_drop_real_vue_lifecycle_reaches_gpu_and_releases_each_snapshot', '--', '--ignored', '--nocapture'], {
    cwd: root, env, encoding: 'utf8', timeout: 600000,
  })
  fs.writeFileSync(path.join(directory, 'lifecycle.log'), `${lifecycleRun.stdout || ''}${lifecycleRun.stderr || ''}`, { flag: 'wx' })
  assert.ifError(lifecycleRun.error)
  assert.equal(lifecycleRun.status, 0, lifecycleRun.stderr || lifecycleRun.stdout)
  assert.match(lifecycleRun.stdout, /1 passed; 0 failed/)
  for (const dpi of [1, 1.5, 2]) {
    assert.match(lifecycleRun.stdout, new RegExp(`file-drop-author: PASS dpi=${dpi} replies=6 glyphs=\\d+`))
    assert.ok(fs.statSync(path.join(directory, `lifecycle-${dpi}-final.png`)).size > 1000)
  }
  assert.match(lifecycleRun.stdout, /file-drop-author: PASS QuickJS\/Vue\/host-batch\/snapshot\/release\/GPU\/unmount/)
  const pickerRun = runGpuSync('cargo', ['test', '--offline', '--locked', '--release', '-p', 'crabpad-runtime', '--bin', 'crabpad-native',
    'file_picker_real_vue_author_reads_snapshots_and_returns_to_idle', '--', '--ignored', '--nocapture'], {
    cwd: root, env, encoding: 'utf8', timeout: 600000,
  })
  fs.writeFileSync(path.join(pickerDirectory, 'picker.log'), `${pickerRun.stdout || ''}${pickerRun.stderr || ''}`, { flag: 'wx' })
  assert.ifError(pickerRun.error)
  assert.equal(pickerRun.status, 0, pickerRun.stderr || pickerRun.stdout)
  assert.match(pickerRun.stdout, /1 passed; 0 failed/)
  for (const dpi of [1, 1.5, 2]) {
    assert.ok(fs.statSync(path.join(pickerDirectory, `picker-${dpi}-final.png`)).size > 1000)
  }
  assert.match(pickerRun.stdout, /file-picker-author: PASS QuickJS\/Vue\/native-click\/worker\/snapshot\/release\/GPU\/cancel\/idle\/unmount/)
  t.diagnostic(`Real picker author evidence=${pickerDirectory}; injected dialog result is not live OS dialog acceptance`)
})
