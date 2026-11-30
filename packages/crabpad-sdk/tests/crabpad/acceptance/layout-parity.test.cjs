const assert = require('node:assert/strict')
const test = require('node:test')
const fs = require('node:fs')
const path = require('node:path')
const vm = require('node:vm')

const ROOT = path.resolve(__dirname, '../../../../..')
const { selectedTarget } = require('../../helpers/cargo-target.cjs')
const TARGET = selectedTarget()
process.env.CARGO_TARGET_DIR = TARGET
function scratch(prefix) {
  const tmp = path.join(TARGET, 'tmp')
  fs.mkdirSync(tmp, { recursive: true })
  return fs.mkdtempSync(path.join(tmp, prefix))
}
function optional(file) {
  const full = path.join(ROOT, file)
  return fs.existsSync(full) ? require(full) : {}
}
const manifest = optional('packages/crabpad-sdk/crabpad/reference/webref/layout-cases.cjs')
const parity = optional('packages/crabpad-sdk/crabpad/lib/layout-parity.cjs')
function api(name) {
  assert.equal(typeof parity[name], 'function', `missing layout-parity.${name}`)
  return parity[name]
}
const spec = {
  id: 'example-960', width: 960, height: 360,
  expected: { root: [0, 0, 960, 360], box: [40, 24, 320, 180], child: [144, 104, 40, 20] },
  expectedParents: { root: null, box: 'root', child: 'box' },
}
const context = { runId: 'unit-run', sourceHash: 'a'.repeat(64), dpi: 1.5 }
function envelope(side, changes = {}) {
  return {
    schemaVersion: 1, runId: context.runId, sourceHash: context.sourceHash,
    caseId: spec.id, viewport: { width: spec.width, height: spec.height }, dpi: context.dpi,
    rects: Object.entries(spec.expected).map(([id, css]) => ({
      id, parent: id === 'root' ? null : id === 'box' ? 'root' : 'box',
      css: [...css], physical: css.map((v) => v * context.dpi),
    })),
    ...changes,
  }
}
function compare(native = envelope('native'), browser = envelope('browser'), extra = {}) {
  return api('compareLayout')({ caseSpec: spec, native, browser, ...context, ...extra })
}

test('layout manifest: exact contract, both width bands, three DPI values, explicit unsupported boundary', () => {
  assert.equal(manifest.schemaVersion, 1)
  assert.deepEqual(manifest.dpis, [1, 1.5, 2])
  assert.ok(Array.isArray(manifest.cases) && manifest.cases.length > 0)
  api('assertManifest')(manifest)
  const families = [
    'flex-row-center', 'flex-column-center', 'grid-center', 'padding-margin-px',
    'margin-auto-block', 'margin-auto-flex', 'negative-margin',
    'percentage-padding', 'percentage-margin', 'percentage-gap',
    'align-self-stretch', 'border-box', 'content-box', 'border-edges',
    'flex-grow', 'em-short-long', 'em-long-short',
  ]
  for (const family of families) for (const width of [960, 480]) {
    const item = manifest.cases.find((c) => c.id === `${family}-${width}`)
    assert.ok(item, `missing required fixture ${family}-${width}`)
    assert.equal(item.width, width)
    assert.deepEqual(item.expected.root, [0, 0, width, item.height])
    assert.ok(Object.keys(item.expected).length >= 3 && Object.keys(item.expected).length <= 5, '2–4 empty boxes outside root')
  }
  for (const id of ['position-static', 'position-fixed', 'calc-percent-size']) {
    assert.ok(manifest.unsupported.some((item) => item.id === id && item.reason), `unsupported must be explicit: ${id}`)
    assert.ok(!manifest.cases.some((item) => item.id.startsWith(id)), 'do not count unsupported as green')
  }
})

test('first fixture publishes the agreed mathematical rectangles, not measured baselines', () => {
  const item = (manifest.cases || []).find((c) => c.id === 'flex-row-center-960')
  assert.ok(item, 'missing first shared fixture')
  assert.deepEqual(item, {
    id: 'flex-row-center-960', width: 960, height: 360,
    expected: { root: [0, 0, 960, 360], row: [40, 24, 320, 180], 'row-a': [144, 104, 40, 20], 'row-b': [196, 94, 60, 40] },
    expectedParents: { root: null, row: 'root', 'row-a': 'row', 'row-b': 'row' },
  })
})

test('percentage padding: independent border-box math respects zero-content floor at W=480/900/960', () => {
  // CSS percentage padding resolves both axes against containing-block WIDTH.
  // A border-box content height cannot go below zero; padding alone can exceed 180px.
  const mathematical = (width) => {
    const horizontal = width * 0.05, vertical = width * 0.1
    const contentHeight = Math.max(0, 180 - vertical - vertical)
    return { percent: [40, 24, 320, contentHeight + vertical + vertical], 'percent-item': [40 + horizontal, 24 + vertical, 60, 40] }
  }
  for (const [width, height, child] of [
    [480, 180, [64, 72, 60, 40]],
    [900, 180, [85, 114, 60, 40]],
    [960, 192, [88, 120, 60, 40]],
  ]) {
    assert.deepEqual(mathematical(width), { percent: [40, 24, 320, height], 'percent-item': child })
  }
  for (const width of [480, 960]) {
    const c = manifest.cases.find((item) => item.id === `percentage-padding-${width}`)
    assert.deepEqual({ percent: c.expected.percent, 'percent-item': c.expected['percent-item'] }, mathematical(width), `border-box usedHeight=max(180,0.2*${width})`)
  }
  assert.equal(manifest.cases.length * manifest.dpis.length, 102, 'boundary math must not add or drop certified pairs')
})

test('expected parents: manifest independently names every fixture parent, not an inferred agreement between engines', () => {
  const families = {
    'flex-row-center': { row: 'root', 'row-a': 'row', 'row-b': 'row' },
    'flex-column-center': { column: 'root', 'column-a': 'column', 'column-b': 'column' },
    'grid-center': { grid: 'root', 'grid-item': 'grid' },
    'padding-margin-px': { padded: 'root', 'padded-item': 'padded' },
    'margin-auto-block': { block: 'root', 'block-item': 'block' },
    'margin-auto-flex': { flex: 'root', 'flex-left': 'flex', 'flex-right': 'flex' },
    'negative-margin': { negative: 'root', 'negative-a': 'negative', 'negative-b': 'negative' },
    'percentage-padding': { percent: 'root', 'percent-item': 'percent' },
    'percentage-margin': { percent: 'root', 'percent-item': 'percent' },
    'percentage-gap': { percent: 'root', 'gap-a': 'percent', 'gap-b': 'percent' },
    'align-self-stretch': { stretch: 'root', 'stretch-item': 'stretch' },
    'border-box': { sized: 'root', 'sized-item': 'sized' },
    'content-box': { sized: 'root', 'sized-item': 'sized' },
    'border-edges': { bordered: 'root', 'bordered-item': 'bordered' },
    'flex-grow': { grow: 'root', 'grow-a': 'grow', 'grow-b': 'grow', 'grow-c': 'grow' },
    'em-short-long': { em: 'root', 'em-item': 'em' },
    'em-long-short': { em: 'root', 'em-item': 'em' },
  }
  for (const [family, parents] of Object.entries(families)) for (const width of [480, 960]) {
    const c = manifest.cases.find((item) => item.id === `${family}-${width}`)
    assert.deepEqual(c.expectedParents, { root: null, ...parents }, c.id)
  }
})

test('expected parents: matching acyclic wrong parents fail on each side against the independent contract', () => {
  const c = manifest.cases.find((item) => item.id === 'flex-row-center-960')
  const a = {
    ...envelope('native'), caseId: c.id,
    rects: Object.entries(c.expected).map(([id, css]) => ({
      id, parent: id === 'root' ? null : id === 'row' || id === 'row-a' ? 'root' : 'row',
      css: [...css], physical: css.map((v) => v * context.dpi),
    })),
  }
  const b = JSON.parse(JSON.stringify(a))
  const result = api('compareLayout')({ caseSpec: c, native: a, browser: b, ...context })
  assert.equal(result.ok, false, 'native/browser agreeing on row-a=>root must not certify it')
  for (const side of ['native', 'browser']) {
    assert.ok(result.failures.some((f) => f.side === side && f.kind === 'parent' && f.id === 'row-a' && /actual=.*root.*expected=.*row/.test(f.message)), `${side} must report its actual and expected parent`)
  }
})

test('expected parents: absent, extra, missing IDs, invalid targets and cycles fail closed in both manifest and comparator', () => {
  for (const mutate of [
    (c) => { delete c.expectedParents },
    (c) => { c.expectedParents = null },
    (c) => { delete c.expectedParents.child },
    (c) => { c.expectedParents.extra = 'root' },
    (c) => { c.expectedParents.root = 'box' },
    (c) => { c.expectedParents.child = null },
    (c) => { c.expectedParents.child = 'absent' },
    (c) => { c.expectedParents.child = 'child' },
    (c) => { c.expectedParents.box = 'child' },
  ]) {
    const c = JSON.parse(JSON.stringify(spec)); mutate(c)
    assert.throws(() => api('assertManifest')({ schemaVersion: 1, dpis: [1, 1.5, 2], cases: [c], unsupported: [] }), /parent/i)
    assert.throws(() => compare(undefined, undefined, { caseSpec: c }), /parent/i)
  }
})

test('fixture really compiles every case into exactly the manifest element set, without text or expected-driven geometry', async () => {
  const file = path.join(ROOT, 'ui/src/scaffold/LayoutFixture.vue')
  assert.ok(fs.existsSync(file), 'missing shared LayoutFixture.vue')
  const esbuild = require(path.join(ROOT, 'ui/node_modules/esbuild'))
  const { NATIVE_VUE, naiveEsmPlugin, nativeVuePlugin, vueSfcPlugin } = require('../../helpers/native-ui-compiler.cjs')
  const result = await esbuild.build({
    absWorkingDir: ROOT,
    stdin: {
      contents: `import './packages/crabpad-sdk/vue-native/runtime/host-shims.js'; import {createRenderer} from 'vue'; import Fixture from './ui/src/scaffold/LayoutFixture.vue'; import {createShell} from './packages/crabpad-sdk/vue-native/runtime/ops-core.js'; export function mount(caseId) { const shell=createShell(); const app=createRenderer({patchProp:shell.patchProp,...shell.nodeOps}).createApp(Fixture,{caseId}); app.config.errorHandler=shell.onError; app.config.warnHandler=shell.onWarn; app.mount(shell.makeRoot('ROOT')); return {ops:shell.take(),errors:shell.errs,stop:()=>app.unmount()}; }`,
      resolveDir: ROOT, sourcefile: 'layout-fixture-contract.js',
    },
    bundle: true, write: false, format: 'cjs', platform: 'neutral', minify: true,
    conditions: ['require', 'default'], mainFields: ['module', 'main'],
    alias: { vue: NATIVE_VUE }, nodePaths: [path.join(ROOT, 'ui/node_modules')],
    define: { 'process.env.NODE_ENV': '"production"', __VUE_OPTIONS_API__: 'true', __VUE_PROD_DEVTOOLS__: 'false' },
    plugins: [naiveEsmPlugin, nativeVuePlugin, vueSfcPlugin], logLevel: 'silent',
  })
  assert.ok((manifest.cases || []).length > 0, 'no manifest cases to exercise')
  for (const c of manifest.cases) {
    const module = { exports: {} }
    const sandbox = { module, exports: module.exports }
    vm.runInNewContext(result.outputFiles[0].text, sandbox, { timeout: 10000 })
    const mounted = module.exports.mount(c.id)
    try {
      assert.equal(mounted.errors.error, '', c.id)
      assert.equal(mounted.errors.warn, '', c.id)
      const ids = mounted.ops.split('\x1e').map((op) => op.split('\x1f'))
        .filter((op) => op[0] === 'p' && op[2] === 'data-layout-id').map((op) => op[3])
      assert.equal(new Set(ids).size, ids.length, `duplicate fixture id: ${c.id}`)
      assert.deepEqual(ids.sort(), Object.keys(c.expected).sort(), c.id)
      const ops = mounted.ops.split('\x1e').map((op) => op.split('\x1f'))
      const layoutIds = new Map(ops.filter((op) => op[0] === 'p' && op[2] === 'data-layout-id').map((op) => [op[1], op[3]]))
      const nodeParents = new Map(ops.filter((op) => op[0] === 'i').map((op) => [op[1], op[2]]))
      const actualParents = Object.fromEntries([...layoutIds].map(([nodeId, id]) => {
        let parent = nodeParents.get(nodeId)
        while (parent && !layoutIds.has(parent)) parent = nodeParents.get(parent)
        return [id, layoutIds.get(parent) ?? null]
      }))
      assert.deepEqual(actualParents, c.expectedParents, `${c.id}: expected parent map must match real fixture nesting`)
      const text = mounted.ops.split('\x1e').map((op) => op.split('\x1f'))
        .filter((op) => op[0] === 't' && (op[2] || '').trim())
      assert.deepEqual(text, [], 'empty boxes must not depend on fonts')
    } finally { mounted.stop() }
  }
  const source = fs.readFileSync(file, 'utf8')
  assert.doesNotMatch(source, /\bexpected\b|\.physical\b|\.css\b|defineExpose/, 'fixture cannot render from expected rectangles or expose state setters')
})

test('parity: valid native physical and browser CSS envelopes pass all individual axes', () => {
  const result = compare()
  assert.equal(result.ok, true, JSON.stringify(result.failures))
  assert.equal(result.checks, Object.keys(spec.expected).length * 4 * 3)
  assert.deepEqual(result.failures, [])
})

test('parity: every axis fails independently; matching two wrong engines cannot defeat mathematical expectations', () => {
  for (let axis = 0; axis < 4; axis++) {
    const a = envelope('native'), b = envelope('browser')
    for (const e of [a, b]) {
      e.rects[2].css[axis] += 2
      e.rects[2].physical[axis] += 3
    }
    const result = compare(a, b)
    assert.equal(result.ok, false, `axis ${axis}`)
    assert.ok(result.failures.some((f) => f.id === 'child' && f.axis === ['x', 'y', 'w', 'h'][axis] && f.kind === 'expected'))
  }
})

test('parity: physical tolerance is bounded and never becomes a 12/24 CSS-pixel allowance', () => {
  const a = envelope('native')
  a.rects[2].physical[0] += 0.75
  a.rects[2].css[0] += 0.5
  assert.equal(compare(a).ok, true)
  a.rects[2].physical[0] += 0.5
  a.rects[2].css[0] += 1 / 3
  assert.equal(compare(a).ok, false)
  assert.throws(() => compare(undefined, undefined, { tolerancePhysical: 12 }), /tolerance/i)
})

test('parity: missing, duplicate, extra, nonfinite, wrong-parent and unit-corrupt rectangles fail closed', () => {
  const mutations = [
    (e) => e.rects.pop(),
    (e) => e.rects.push({ ...e.rects[1] }),
    (e) => e.rects.push({ id: 'extra', parent: 'root', css: [0, 0, 1, 1], physical: [0, 0, 1.5, 1.5] }),
    (e) => { e.rects[1].css[0] = NaN },
    (e) => { e.rects[1].physical[2] = Infinity },
    (e) => { e.rects[1].physical[3] = null },
    (e) => { e.rects[1].parent = 'absent' },
    (e) => { e.rects[1].parent = 'child' },
    (e) => { e.rects[1].css[0] *= context.dpi },
  ]
  for (const mutate of mutations) {
    const a = envelope('native'); mutate(a)
    const result = compare(a)
    assert.equal(result.ok, false, String(mutate))
    assert.ok(result.failures.every((f) => f.message && f.side), 'failure must carry attribution')
  }
  const b = envelope('browser'); b.rects[2].parent = 'root'
  assert.equal(compare(undefined, b).ok, false, 'parent relation differs across engines')
})

test('parity: stale identity, missing/wrong viewport or DPR, wrong schema and error payload cannot pass', () => {
  for (const changes of [
    { runId: 'old-run' }, { sourceHash: 'b'.repeat(64) }, { caseId: 'other' },
    { schemaVersion: 0 }, { viewport: { width: 959, height: 360 } },
    { viewport: null }, { dpi: 1 }, { error: 'RENDER-ERROR' }, { rects: [] },
  ]) {
    assert.equal(compare(envelope('native'), envelope('browser', changes)).ok, false, JSON.stringify(changes))
  }
})

test('manifest guard rejects empty, duplicate or invalid cases rather than reducing coverage', () => {
  const validate = api('assertManifest')
  const good = { schemaVersion: 1, dpis: [1, 1.5, 2], cases: [spec], unsupported: [] }
  assert.equal(validate(good), good)
  for (const bad of [
    { ...good, cases: [] }, { ...good, dpis: [1, 2] },
    { ...good, cases: [spec, spec] },
    { ...good, cases: [{ ...spec, expected: {} }] },
    { ...good, cases: [{ ...spec, expected: { ...spec.expected, child: [0, 0, -1, 20] } }] },
  ]) assert.throws(() => validate(bad))
})

test('check-layout import is inert and main never treats a missing native binary as a skip', async () => {
  const check = optional('packages/crabpad-sdk/crabpad/reference/check-layout.cjs')
  assert.equal(typeof check.main, 'function', 'check-layout exports main() without running on require')
  const logs = []
  const code = await check.main(['--exe', path.join(TARGET, 'definitely-missing-layout.exe')], { log: (s) => logs.push(s) })
  assert.equal(code, 1)
  assert.ok(logs.some((s) => /FAIL/.test(s)))
  assert.ok(!logs.some((s) => /verdict: PASS/.test(s)))
})

test('provenance: native must match the current author stylesheet and native bundle when supplied', () => {
  const hashes = { authorStylesHash: 'c'.repeat(64), nativeBundleHash: 'd'.repeat(64) }
  assert.equal(compare(undefined, undefined, hashes).ok, false, 'missing provenance is not silently accepted')
  assert.equal(compare(envelope('native', hashes), undefined, hashes).ok, true)
  assert.equal(compare(envelope('native', { ...hashes, nativeBundleHash: 'e'.repeat(64) }), undefined, hashes).ok, false)
})

test('layout builder is import-safe and emits one browser bundle with real fixture CSS and a source seal under target', async () => {
  const builder = optional('packages/crabpad-sdk/crabpad/reference/build-layoutref.cjs')
  assert.equal(typeof builder.main, 'function')
  const dir = scratch('layoutref-build-')
  const result = await builder.main({ outDir: dir })
  assert.ok(fs.existsSync(result.html))
  assert.ok(fs.existsSync(result.css))
  assert.ok(fs.existsSync(result.js))
  const css = fs.readFileSync(result.css, 'utf8')
  assert.match(css, /\.layout-fixture-content-box/)
  assert.match(css, /box-sizing:content-box|box-sizing: content-box/)
  const seal = JSON.parse(fs.readFileSync(path.join(dir, 'sources.json'), 'utf8'))
  assert.match(seal.sourceHash, /^[a-f0-9]{64}$/)
  assert.match(seal.cssHash, /^[a-f0-9]{64}$/)
  assert.ok(seal.sources.some((s) => s.path === 'ui/src/scaffold/LayoutFixture.vue' && s.sha256 === seal.sourceHash))
  assert.ok(seal.sources.some((s) => s.path === 'ui/src/styles.css'))
  assert.ok(seal.sources.some((s) => s.path === 'packages/crabpad-sdk/crabpad/reference/webref/layout-cases.cjs'))
  assert.ok(!seal.sources.some((s) => /(?:^|\/)(?:vue-native|cssr-native|host-shims)\.js$/.test(s.path)), 'browser must use real DOM runtime')
  await assert.rejects(builder.main({ outDir: path.dirname(TARGET) }), /target/i)
})

test('browser collector reads measured CSS rectangles, actual viewport/DPR and parents without substituting expected geometry', async () => {
  const entry = path.join(ROOT, 'packages/crabpad-sdk/crabpad/reference/webref/entries/layout.js')
  assert.ok(fs.existsSync(entry), 'missing browser fixture entry')
  const esbuild = require(path.join(ROOT, 'ui/node_modules/esbuild'))
  const { createVueSfcPlugin } = require('../../helpers/native-ui-compiler.cjs')
  const result = await esbuild.build({
    entryPoints: [entry], bundle: true, write: false,
    outfile: path.join(TARGET, 'not-written/collector.cjs'),
    format: 'cjs', platform: 'browser', minify: true,
    conditions: ['require', 'default'], mainFields: ['module', 'main'],
    define: { 'process.env.NODE_ENV': '"production"', __VUE_OPTIONS_API__: 'true', __VUE_PROD_DEVTOOLS__: 'false' },
    nodePaths: [path.join(ROOT, 'ui/node_modules')], plugins: [createVueSfcPlugin({ browserStyles: true })], logLevel: 'silent',
  })
  const module = { exports: {} }
  vm.runInNewContext(result.outputFiles.find((f) => f.path.endsWith('.cjs')).text, { module, exports: module.exports }, { timeout: 10000 })
  const collect = module.exports.collectLayout
  assert.equal(typeof collect, 'function')
  const nodes = Object.entries(spec.expected).map(([id, css]) => ({
    getAttribute: (key) => key === 'data-layout-id' ? id : null,
    getBoundingClientRect: () => ({ x: css[0] + (id === 'child' ? 7 : 0), y: css[1], width: css[2], height: css[3] }),
    parentElement: null,
    closest() { return this },
  }))
  nodes[1].parentElement = nodes[0]; nodes[2].parentElement = nodes[1]
  const document = { querySelectorAll: () => nodes }
  const measured = JSON.parse(JSON.stringify(collect({ document, view: { innerWidth: 959, innerHeight: 360, devicePixelRatio: 2, __layoutBuild: { browserSourceHash: 'b'.repeat(64), browserJsHash: 'c'.repeat(64), browserCssHash: 'd'.repeat(64) } }, caseSpec: spec, ...context })))
  assert.deepEqual(measured.viewport, { width: 959, height: 360 }, 'must read actual viewport')
  assert.equal(measured.dpi, 2, 'must read actual DPR rather than copy requested DPI')
  assert.deepEqual(measured.rects[2].css, [151, 104, 40, 20], 'must read DOMRect, not expected')
  assert.deepEqual(measured.rects[2].physical, [302, 208, 80, 40])
  assert.equal(measured.rects[2].parent, 'box')

  const waitViewport = module.exports.waitForLayoutViewport
  assert.equal(typeof waitViewport, 'function', 'collector must wait for its actual viewport before measuring')
  let frame = 0
  const view = {
    innerWidth: 0, innerHeight: 0, devicePixelRatio: 1.818,
    setTimeout, clearTimeout,
    requestAnimationFrame(callback) {
      frame++
      if (frame >= 2) Object.assign(this, { innerWidth: 960, innerHeight: 360, devicePixelRatio: 1 })
      callback()
    },
  }
  await waitViewport({ view, caseSpec: spec, maxFrames: 6 })
  assert.ok(frame >= 3, 'require two consecutive matching viewport/DPR observations')
  frame = 0
  view.requestAnimationFrame = (callback) => { frame++; callback() }
  view.innerWidth = 959
  await assert.rejects(waitViewport({ view, caseSpec: spec, maxFrames: 4 }), /viewport.*959.*960/i)
  assert.equal(frame, 4, 'wrong viewport must fail at the bound, not measure stale geometry')
})

test('browser dump parser requires exactly one complete result and rejects error payloads', () => {
  const parse = api('parseBrowserDump')
  const result = envelope('browser')
  const html = `<html><script id="layout-result" type="application/json">${JSON.stringify(result)}</script></html>`
  assert.deepEqual(parse(html), result)
  for (const bad of ['', '<html>loading</html>', `${html}${html}`, '<script id="layout-result" type="application/json">{broken</script>', '<script id="layout-result" type="application/json">{"error":"PAGE-ERROR"}</script>']) {
    assert.throws(() => parse(bad), /result|JSON|ERROR|error/i)
  }
})

// Synthetic process-boundary probes only: these rectangles are NOT browser/native evidence.
// Real matrix certification still requires 102 measured browser/native envelope pairs.
test('imported browser results: fail-closed parser and full-matrix CLI contract without a browser process', async (t) => {
  const { createHash } = require('node:crypto')
  const { createRequire } = require('node:module')
  const sha = (bytes) => createHash('sha256').update(bytes).digest('hex')
  const dir = scratch('layout-import-contract-')
  t.after(() => fs.rmSync(dir, { recursive: true, force: true }))
  const reference = await optional('packages/crabpad-sdk/crabpad/reference/build-layoutref.cjs').main({ outDir: path.join(dir, 'reference') })
  const sourceHash = reference.seal.sourceHash
  const browserSeals = {
    browserSourceHash: reference.seal.browserSourceHash,
    browserJsHash: reference.seal.jsHash,
    browserCssHash: reference.seal.cssHash,
  }
  const runId = 'synthetic-import-contract'
  const makeResult = (c, dpi) => ({
    schemaVersion: 1, runId, sourceHash, ...browserSeals, caseId: c.id,
    viewport: { width: c.width, height: c.height }, dpi,
    rects: Object.entries(c.expected).map(([id, css]) => ({
      id, parent: c.expectedParents[id], css: [...css], physical: css.map((v) => v * dpi),
    })),
  })
  const fullIndex = () => ({
    schemaVersion: 1, runId, sourceHash, ...browserSeals,
    results: manifest.cases.flatMap((c) => manifest.dpis.map((dpi) => makeResult(c, dpi))),
  })
  let serial = 0
  const writeIndex = (index) => {
    const file = path.join(dir, `input-${serial++}.json`)
    fs.writeFileSync(file, JSON.stringify(index) + '\n')
    return file
  }
  const check = optional('packages/crabpad-sdk/crabpad/reference/check-layout.cjs')

  await t.test('reader preserves actual records and supplied identity; missing DPI records are never synthesized', () => {
    assert.equal(typeof check.readBrowserResults, 'function', 'check-layout must export readBrowserResults')
    const index = fullIndex()
    assert.equal(index.results.length, 102)
    const file = writeIndex(index)
    const parsed = check.readBrowserResults(file)
    assert.equal(parsed.runId, runId)
    assert.equal(parsed.sourceHash, sourceHash)
    assert.deepEqual(parsed.results, index.results)
    assert.equal(parsed.fileHash, sha(fs.readFileSync(file)), 'hash the exact imported file bytes')
    const partial = fullIndex(); partial.results = partial.results.filter((r) => r.dpi === 1)
    assert.equal(check.readBrowserResults(writeIndex(partial)).results.length, 34)
  })

  await t.test('reader rejects missing files, malformed JSON/schema/errors, stale identities, duplicate/extra cases and wrong DPR', () => {
    assert.equal(typeof check.readBrowserResults, 'function', 'check-layout must export readBrowserResults')
    assert.throws(() => check.readBrowserResults(path.join(dir, 'missing.json')), /browser.*(read|missing|ENOENT)/i)
    const broken = path.join(dir, 'broken.json'); fs.writeFileSync(broken, '{broken')
    assert.throws(() => check.readBrowserResults(broken), /JSON/i)
    for (const [label, mutate, reason] of [
      ['schema', (v) => { v.schemaVersion = 2 }, /schemaVersion/i],
      ['runId', (v) => { v.runId = '' }, /runId/i],
      ['hash', (v) => { v.sourceHash = 'invalid' }, /sourceHash/i],
      ['results', (v) => { v.results = {} }, /results/i],
      ['index error', (v) => { v.error = 'PAGE-ERROR' }, /PAGE-ERROR/],
      ['index errors', (v) => { v.errors = ['PAGE-ERROR'] }, /PAGE-ERROR/],
      ['index malformed errors', (v) => { v.errors = 'PAGE-ERROR' }, /error/i],
      ['null record', (v) => { v.results[0] = null }, /result|envelope/i],
      ['record schema', (v) => { v.results[0].schemaVersion = 2 }, /schemaVersion/i],
      ['record run', (v) => { v.results[0].runId = 'stale' }, /runId/i],
      ['record hash', (v) => { v.results[0].sourceHash = 'f'.repeat(64) }, /sourceHash/i],
      ['record error', (v) => { v.results[0].error = 'RENDER-ERROR' }, /RENDER-ERROR/],
      ['record errors', (v) => { v.results[0].errors = ['RENDER-ERROR'] }, /RENDER-ERROR/],
      ['record malformed errors', (v) => { v.results[0].errors = {} }, /error/i],
      ['duplicate', (v) => { v.results.push(v.results[0]) }, /duplicate/i],
      ['extra case', (v) => { v.results.push({ ...v.results[0], caseId: 'unknown-case' }) }, /case/i],
      ['wrong DPR', (v) => { v.results[0].dpi = 1.25 }, /dpi|DPR/i],
      ['string DPR', (v) => { v.results[0].dpi = '1' }, /dpi|DPR/i],
      ['missing viewport', (v) => { delete v.results[0].viewport }, /viewport/i],
      ['missing rects', (v) => { delete v.results[0].rects }, /rects/i],
    ]) {
      const index = fullIndex(); mutate(index)
      assert.throws(() => check.readBrowserResults(writeIndex(index)), reason, label)
    }
  })

  await t.test('imported seal reader rejects missing, malformed or mismatched source/JS/CSS hashes instead of sealing old records', () => {
    const sealedIndex = () => {
      const index = fullIndex()
      // Pure parsing contract: these literal identities are not captured browser evidence.
      for (const key of ['browserSourceHash', 'browserJsHash', 'browserCssHash']) {
        index[key] = '1'.repeat(64)
        for (const result of index.results) result[key] = index[key]
      }
      return index
    }
    const good = sealedIndex()
    assert.equal(check.readBrowserResults(writeIndex(good)).results.length, 102)
    for (const key of ['browserSourceHash', 'browserJsHash', 'browserCssHash']) for (const [label, mutate] of [
      ['missing index', (v) => { delete v[key] }],
      ['invalid index', (v) => { v[key] = 'invalid' }],
      ['missing envelope', (v) => { delete v.results[0][key] }],
      ['mismatched envelope', (v) => { v.results[0][key] = '2'.repeat(64) }],
    ]) {
      const index = sealedIndex(); mutate(index)
      assert.throws(() => check.readBrowserResults(writeIndex(index)), new RegExp(key), `${label} ${key}`)
    }
  })

  // Replace only the process boundary. The real builder, runner and comparator execute;
  // any attempt to spawn Edge (including fallback on absent records) fails this test.
  const exe = path.join(dir, 'synthetic-native.cjs')
  fs.writeFileSync(exe, '// Synthetic native process boundary; not product output.\n')
  const nativeCalls = []
  let nativeChange = () => {}
  const file = path.join(ROOT, 'packages/crabpad-sdk/crabpad/reference/check-layout.cjs')
  const localRequire = createRequire(file)
  const module = { exports: {} }
  const runnerProcess = { env: { ...process.env } }
  delete runnerProcess.env.CRABPAD_LAYOUT_BROWSER_RESULTS
  vm.runInNewContext(fs.readFileSync(file, 'utf8'), {
    module, exports: module.exports, __dirname: path.dirname(file), process: runnerProcess, console, URL,
    require: (name) => name === 'node:child_process' ? { spawnSync: (program, args, { env }) => {
      assert.equal(program, exe, 'import mode must never spawn a browser')
      assert.equal(env.CRABPAD_BUNDLE_DIR, path.join(TARGET, 'bundles'))
      const option = (key) => args[args.indexOf(key) + 1]
      const c = manifest.cases.find((item) => item.id === option('--layout-case'))
      assert.ok(c, 'native matrix case must be from the manifest')
      const dpi = Number(option('--dpi'))
      nativeCalls.push({ caseId: c.id, dpi, runId: option('--layout-run'), sourceHash: option('--layout-source') })
      const result = {
        ...makeResult(c, dpi), runId: option('--layout-run'), sourceHash: option('--layout-source'),
        authorStylesHash: sha(fs.readFileSync(path.join(ROOT, 'backend/crates/crabpad-runtime/src/vline/native-styles.tbl'))),
        nativeBundleHash: sha(fs.readFileSync(path.join(env.CRABPAD_BUNDLE_DIR, 'ui-bundle.cjs'))),
      }
      nativeChange(result)
      fs.writeFileSync(option('--layout-json'), JSON.stringify(result))
      return { status: 0, stdout: 'layout-json: PASS synthetic-unit-probe\n', stderr: '' }
    } } : localRequire(name),
  }, { filename: file })
  await t.test('missing import refuses shell collection before constructing evidence or spawning any process', async () => {
    nativeCalls.length = 0
    const out = path.join(dir, 'missing-collector-evidence'), logs = []
    const code = await module.exports.main(['--exe', exe, '--edge', exe, '--out', out], { log: line => logs.push(line) })
    assert.equal(code, 1)
    assert.equal(nativeCalls.length, 0, 'no browser/native execution without measured results')
    assert.equal(fs.existsSync(out), false, 'fail before building a substitute reference')
    assert.match(logs.join('\n'), /browser-results|official|官方/)
  })

  const runImport = async (index, change = () => {}) => {
    nativeCalls.length = 0; nativeChange = change
    const input = writeIndex(index)
    const out = path.join(dir, `evidence-${serial++}`)
    const logs = []
    const code = await module.exports.main([
      '--exe', exe, '--edge', path.join(dir, 'edge-must-not-be-required.exe'),
      '--browser-results', input, '--out', out,
    ], { log: (line) => logs.push(line) })
    const verdict = path.join(out, 'verdict.json')
    return { code, logs: logs.join('\n'), input, summary: fs.existsSync(verdict) ? JSON.parse(fs.readFileSync(verdict, 'utf8')) : undefined }
  }

  await t.test('34 DPI=1 imports are partial NOT PASS; all 68 absent DPI=1.5/2 browser pairs fail', async () => {
    const index = fullIndex(); index.results = index.results.filter((r) => r.dpi === 1)
    const result = await runImport(index)
    assert.equal(result.code, 1)
    assert.doesNotMatch(result.logs, /Browser oracle missing|verdict: PASS/)
    assert.ok(result.summary, `import must reach the full comparator, not reject the CLI: ${result.logs}`)
    assert.equal(result.summary.ok, false)
    assert.equal(result.summary.expectedPairs, 102)
    assert.equal(result.summary.pairs.length, 102)
    assert.equal(result.summary.pairs.filter((p) => p.ok).length, 34)
    assert.equal(result.summary.failures.length, 68, 'every absent browser record is a failure, not a reduced matrix')
    t.diagnostic('SYNTHETIC import probe only: 34 DPI=1 browser records; pairs=102/102; missing browser DPI=1.5:34 + DPI=2:34 = 68 FAIL; partial NOT PASS')
    for (const c of manifest.cases) for (const dpi of [1.5, 2]) {
      assert.ok(result.summary.pairs.some((p) => p.caseId === c.id && p.dpi === dpi && p.ok === false))
      assert.ok(result.summary.failures.some((f) => f.caseId === c.id && f.dpi === dpi && f.side === 'browser' && /Missing envelope/i.test(f.message)))
    }
    assert.equal(nativeCalls.length, 102)
    assert.ok(nativeCalls.every((call) => call.runId === runId && call.sourceHash === sourceHash))
    assert.equal(result.summary.browserResultsHash, sha(fs.readFileSync(result.input)))
    assert.match(result.logs, /verdict: FAIL pairs=102\/102/)
  })

  await t.test('102 synthetic pairs can pass the import contract; comparator still rejects wrong viewport and current native provenance', async () => {
    const result = await runImport(fullIndex())
    assert.equal(result.code, 0, result.logs)
    assert.equal(result.summary.ok, true)
    assert.equal(result.summary.runId, runId)
    assert.equal(result.summary.pairs.length, 102)
    assert.equal(result.summary.browserResultsHash, sha(fs.readFileSync(result.input)))
    for (const [key, value] of Object.entries(browserSeals)) assert.equal(result.summary[key], value, `verdict must preserve verified ${key}`)
    const bad = fullIndex(); bad.results[0].viewport.width--
    const failed = await runImport(bad, (native) => {
      if (native.caseId === manifest.cases[0].id && native.dpi === 1.5) native.nativeBundleHash = '0'.repeat(64)
      if (native.caseId === manifest.cases[0].id && native.dpi === 2) native.authorStylesHash = '0'.repeat(64)
    })
    assert.equal(failed.code, 1)
    assert.equal(failed.summary.pairs.length, 102)
    assert.ok(failed.summary.failures.some((f) => f.side === 'browser' && f.kind === 'viewport'))
    assert.ok(failed.summary.failures.some((f) => f.side === 'native' && f.kind === 'provenance' && /nativeBundleHash/.test(f.message)))
    assert.ok(failed.summary.failures.some((f) => f.side === 'native' && f.kind === 'provenance' && /authorStylesHash/.test(f.message)))
  })

  await t.test('imported source/JS/CSS seals must match the current build even when fixture sourceHash still matches', async () => {
    for (const key of ['browserSourceHash', 'browserJsHash', 'browserCssHash']) {
      assert.match(browserSeals[key] || '', /^[a-f0-9]{64}$/, `builder must publish current ${key}`)
      const index = fullIndex(); index[key] = '0'.repeat(64)
      for (const r of index.results) r[key] = index[key]
      const result = await runImport(index)
      assert.equal(result.code, 1, `stale ${key} must not pass`)
      assert.match(result.logs, new RegExp(`${key}.*actual=.*expected=`))
      assert.doesNotMatch(result.logs, /Browser oracle missing|verdict: PASS/)
      assert.equal(nativeCalls.length, 0, 'reject stale browser provenance before executing native pairs')
    }
  })

  await t.test('environment import default skips Edge; explicit CLI input takes precedence', async () => {
    const index = fullIndex(); index.results = index.results.filter((r) => r.dpi === 1)
    const input = writeIndex(index)
    const out = path.join(dir, 'environment-evidence')
    runnerProcess.env.CRABPAD_LAYOUT_BROWSER_RESULTS = input
    try {
      const logs = []
      const code = await module.exports.main([
        '--exe', exe, '--edge', path.join(dir, 'missing-edge.exe'), '--out', out,
      ], { log: (line) => logs.push(line) })
      assert.equal(code, 1)
      assert.doesNotMatch(logs.join('\n'), /Browser oracle missing|verdict: PASS/)
      const summary = JSON.parse(fs.readFileSync(path.join(out, 'verdict.json'), 'utf8'))
      assert.equal(summary.pairs.length, 102)
      assert.equal(summary.pairs.filter((p) => p.ok).length, 34)
      assert.equal(summary.browserResultsHash, sha(fs.readFileSync(input)))
      runnerProcess.env.CRABPAD_LAYOUT_BROWSER_RESULTS = path.join(dir, 'missing-env-input.json')
      assert.equal((await runImport(fullIndex())).code, 0, 'CLI input must override the environment path')
    } finally { delete runnerProcess.env.CRABPAD_LAYOUT_BROWSER_RESULTS }
  })

  await t.test('stale import source fails against the freshly built fixture before native execution', async () => {
    const index = fullIndex(); index.sourceHash = 'f'.repeat(64)
    for (const r of index.results) r.sourceHash = index.sourceHash
    const result = await runImport(index)
    assert.equal(result.code, 1)
    assert.match(result.logs, /sourceHash.*actual=.*expected=/i)
    assert.doesNotMatch(result.logs, /Browser oracle missing|verdict: PASS/)
    assert.equal(nativeCalls.length, 0)
  })

  await t.test('missing import input is FAIL, never an Edge fallback or partial success', async () => {
    nativeCalls.length = 0
    const logs = []
    const code = await module.exports.main([
      '--exe', exe, '--edge', path.join(dir, 'missing-edge.exe'),
      '--browser-results', path.join(dir, 'missing-input.json'), '--out', path.join(dir, 'missing-evidence'),
    ], { log: (line) => logs.push(line) })
    assert.equal(code, 1)
    assert.match(logs.join('\n'), /browser.*(read|missing|ENOENT)/i)
    assert.doesNotMatch(logs.join('\n'), /Browser oracle missing|verdict: PASS/)
    assert.equal(nativeCalls.length, 0)
  })
})
