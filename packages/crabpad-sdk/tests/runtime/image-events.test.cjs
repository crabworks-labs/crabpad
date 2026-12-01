const { testTempRoot } = require('../helpers/project-temp.cjs')
const { test, before: beforeAll, after: afterAll } = require('node:test')
const assert = require('node:assert/strict')
const fs = require('node:fs')
const path = require('node:path')
const { spawnSync } = require('node:child_process')
const { runGpuSync } = require('../helpers/gpu-process.cjs')
const { cargoTestTarget } = require('../helpers/cargo-target.cjs')
const { loadProjectConfig } = require('../../project/project-config.cjs')
const esbuild = require('../../../../ui/node_modules/esbuild')
const plugins = require('../helpers/native-ui-compiler.cjs')
const root = path.resolve(__dirname, '../../../..')
const { createScaffold } = require('../../export/create-scaffold.cjs')

// One real createScaffold per file (≈10 s: cargo metadata plus a 36 MB copy that is read back
// and compared byte for byte). The three offscreen cases share only that starter; each one
// builds its own generation through the project's own cli.cjs and reads target/current.txt only
// after its own build. The unsettled case runs first because it asserts on the bare starter that
// nothing has been published and exactly one generation directory exists.
let starter
beforeAll(t => {
  fs.mkdirSync(testTempRoot(root), { recursive: true })
  const out = fs.mkdtempSync(path.join(testTempRoot(root), 'image-offscreen-'))
  const project = path.join(out, 'author')
  createScaffold(project)
  starter = { out, project, entryFile: loadProjectConfig(project).entryFile }
  t.diagnostic(`Offscreen image starter=${project}`)
})
afterAll(() => { if (starter) fs.rmSync(starter.out, { recursive: true, force: true }) })

function offscreenProject(t) {
  const out = fs.mkdtempSync(path.join(starter.out, 'case-'))
  const { project, entryFile } = starter
  t.diagnostic(`Offscreen image evidence=${out}`)
  const env = { ...process.env, CRABPAD_NODE_MODULES: path.join(root, 'ui/node_modules') }
  const invoke = (label, exe, args) => {
    const run = args.includes('--shot') ? runGpuSync : spawnSync
    const result = run(exe, args, {
      cwd: starter.out, env, encoding: 'utf8', timeout: 120000, windowsHide: true,
    })
    fs.writeFileSync(path.join(out, `${label}.log`), `${result.stdout || ''}${result.stderr || ''}`)
    fs.writeFileSync(path.join(out, `${label}.json`), JSON.stringify({ status: result.status, error: result.error?.message }))
    assert.ifError(result.error)
    return result
  }
  return {
    out,
    project,
    entryFile,
    invoke,
    build: label => invoke(label, process.execPath, [path.join(project, 'native/cli.cjs'), 'build']),
  }
}

test('offscreen images reject unbounded callback-created sources for check and shot', t => {
  const f = offscreenProject(t)
  fs.writeFileSync(f.entryFile, `<script setup>
import { ref, computed } from 'vue'
const revision = ref(0)
const source = computed(() => 'data:image/svg+xml,' + encodeURIComponent('<svg width="12" height="8"><rect id="frame-' + revision.value + '" width="12" height="8" fill="blue"/></svg>'))
</script><template><img :src="source" @load="revision++"/></template>`)
  const built = f.build('build')
  assert.notEqual(built.status, 0, 'check must not claim PASS while each load creates another pending image')
  assert.match(`${built.stdout}${built.stderr}`, /image callbacks did not settle after 8 decode rounds/)
  assert.equal(fs.existsSync(path.join(f.project, 'target/current.txt')), false, 'unsettled images cannot publish an author generation')
  const generations = fs.readdirSync(path.join(f.project, 'target/build'))
  assert.equal(generations.length, 1)
  const png = path.join(f.out, 'unsettled.png')
  const shot = f.invoke('shot', path.join(f.project, 'native/crabpad-native.exe'), ['--root', path.join(f.project, 'target/build', generations[0]), '--shot', png])
  assert.notEqual(shot.status, 0)
  assert.match(`${shot.stdout}${shot.stderr}`, /image callbacks did not settle after 8 decode rounds/)
  assert.equal(fs.existsSync(png), false, 'failed settlement cannot leave a successful-looking PNG')
})

test('offscreen images finish error fallback and callback-created load before presenting', t => {
  const f = offscreenProject(t)
  fs.writeFileSync(f.entryFile, `<script setup>
import { ref } from 'vue'
const svg = (width, fill) => 'data:image/svg+xml,' + encodeURIComponent('<svg width="' + width + '" height="8"><rect width="' + width + '" height="8" fill="' + fill + '"/></svg>')
const source = ref('data:image/svg+xml,' + encodeURIComponent('<svg><filter/></svg>'))
const done = ref(false)
const loaded = event => {
  if (event.target.naturalWidth === 12) source.value = svg(24, '#20a060')
  else done.value = event.target.complete && event.target.naturalWidth === 24 && event.target.naturalHeight === 8
}
</script>
<template><main><img :src="source" @error="source = svg(12, '#d03040')" @load="loaded"/><div class="status" :style="{ background: done ? '#20a060' : '#d03040' }"/></main></template>
<style>body { margin:0; background:white } img { position:absolute; left:12px; top:12px; width:80px; height:64px } .status { position:absolute; left:12px; top:90px; width:80px; height:32px }</style>`)
  const built = f.build('build')
  assert.equal(built.status, 0, built.stderr || built.stdout)
  const generation = fs.readFileSync(path.join(f.project, 'target/current.txt'), 'utf8').trim()
  const png = path.join(f.out, 'settled.png')
  const shot = f.invoke('shot', path.join(f.project, 'native/crabpad-native.exe'), ['--root', path.join(f.project, 'target/build', generation), '--shot', png])
  assert.equal(shot.status, 0, shot.stderr || shot.stdout)
  const image = require('../../../../packages/crabpad-sdk/crabpad/reference/check-webref.cjs').decodePng(png)
  for (const [label, x, y] of [['fallback image', 40, 40], ['load metadata callback', 40, 100]]) {
    const index = (y * image.w + x) * image.ch
    assert.deepEqual([...image.px.subarray(index, index + 3)], [32, 160, 96], `${label}: callback-created images must settle before shot PASS`)
  }
})

test('JPEG orientation reaches ordinary Vue load metadata and the offscreen image', t => {
  const f = offscreenProject(t)
  const jpeg = Buffer.from(fs.readFileSync(path.join(root, 'backend/crates/crabpad-runtime/tests/fixtures/jpeg-orientation.base64'), 'utf8').trim(), 'base64')
  const tiff = Buffer.from('49492a0008000000010012010300010000000600000000000000', 'hex')
  const segment = Buffer.alloc(10 + tiff.length)
  segment.writeUInt16BE(0xffe1)
  segment.writeUInt16BE(tiff.length + 8, 2)
  segment.write('Exif\0\0', 4, 'binary')
  tiff.copy(segment, 10)
  const source = `data:image/jpeg;base64,${Buffer.concat([jpeg.subarray(0, 2), segment, jpeg.subarray(2)]).toString('base64')}`
  fs.writeFileSync(f.entryFile, `<script setup>
import { ref } from 'vue'
const source = ${JSON.stringify(source)}
const done = ref(false)
const load = event => { done.value = event.target.complete && event.target.naturalWidth === 16 && event.target.naturalHeight === 24 }
</script><template><img :src="source" @load="load"/><div class="status" :style="{ background:done ? '#20a060' : '#d03040' }"/></template>
<style>body { margin:0; background:white } img { position:absolute; left:12px; top:12px; width:64px; height:96px; object-fit:contain } .status { position:absolute; left:100px; top:12px; width:32px; height:32px }</style>`)
  const built = f.build('build')
  assert.equal(built.status, 0, built.stderr || built.stdout)
  const generation = fs.readFileSync(path.join(f.project, 'target/current.txt'), 'utf8').trim()
  const png = path.join(f.out, 'orientation.png')
  const shot = f.invoke('shot', path.join(f.project, 'native/crabpad-native.exe'), ['--root', path.join(f.project, 'target/build', generation), '--shot', png])
  assert.equal(shot.status, 0, shot.stderr || shot.stdout)
  const image = require('../../../../packages/crabpad-sdk/crabpad/reference/check-webref.cjs').decodePng(png)
  const pixel = (x, y) => [...image.px.subarray((y * image.w + x) * image.ch, (y * image.w + x) * image.ch + 3)]
  assert.deepEqual(pixel(115, 25), [32, 160, 96], 'load must expose 16x24 after EXIF rotation')
  const [r, g, b] = pixel(28, 28)
  assert.ok(r < 20 && g > 230 && b > 230, `orientation 6 puts the original bottom-left cyan at top-left: rgb=${[r, g, b]}`)
})

test('actual Vue image events traverse decoding, QuickJS, source changes and unmount', async t => {
  const tmp = testTempRoot(root)
  fs.mkdirSync(tmp, { recursive: true })
  const out = fs.mkdtempSync(path.join(tmp, 'image-events-'))
  const bundle = path.join(out, 'images.cjs')
  const built = await esbuild.build({
    absWorkingDir: root,
    stdin: { contents: `
      import { mountNative } from './packages/crabpad-sdk/vue-native/runtime/starter-runtime.js'
      import Component from './packages/crabpad-sdk/tests/fixtures/image-events.vue'
      mountNative(Component)
      VLINE.imageProbe = () => JSON.stringify(globalThis.__imageFixture.snapshot())
      VLINE.imageCommand = json => globalThis.__imageFixture.command(json)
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
  const compile = spawnSync('cargo', ['build', '--offline', '--locked', '--release', '-p', 'crabpad-runtime', '--example', 'image-events'], {
    cwd: root, env, encoding: 'utf8', timeout: 600000,
  })
  fs.writeFileSync(path.join(out, 'compile.log'), `${compile.stdout || ''}${compile.stderr || ''}`)
  assert.ifError(compile.error)
  assert.equal(compile.status, 0, compile.stderr || compile.stdout)
  const run = spawnSync(path.join(target, 'release/examples', process.platform === 'win32' ? 'image-events.exe' : 'image-events'), [bundle], {
    cwd: root, env, encoding: 'utf8', timeout: 120000,
  })
  fs.writeFileSync(path.join(out, 'run.log'), `${run.stdout || ''}${run.stderr || ''}`)
  t.diagnostic(`Image event evidence=${out}`)
  assert.ifError(run.error)
  assert.equal(run.status, 0, run.stderr || run.stdout)
  assert.match(run.stdout, /image-events: PASS QuickJS\/Vue\/worker\/load\/error\/metadata\/generation\/unmount\/fallback/)
})
