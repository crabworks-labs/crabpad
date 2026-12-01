// Synthetic PNG/envelope fixtures test the importer and the real parity predicates only.
// They are NOT browser/native capture evidence. No browser, CDP, DOMRect or DPR shim runs.
const assert = require('node:assert/strict')
const test = require('node:test')
const { before } = require('node:test')
const fs = require('node:fs')
const path = require('node:path')
const vm = require('node:vm')
const zlib = require('node:zlib')
const { createHash } = require('node:crypto')
const { createRequire } = require('node:module')
const { spawnSync } = require('node:child_process')
const { ownedScratch } = require('../helpers/cargo-target.cjs')
const { testTempRoot } = require('../helpers/project-temp.cjs')

const ROOT = path.resolve(__dirname, '../../../..')
const CHECKER = path.join(ROOT, 'packages/crabpad-sdk/crabpad/reference/check-webref.cjs')
const HELPER = path.join(ROOT, 'packages/crabpad-sdk/crabpad/lib/webref-browser-results.cjs')
const RUN = ownedScratch(test, 'webref-import-fixtures-')
const sha = (bytes) => createHash('sha256').update(bytes).digest('hex')
const FRAME_NAMES = ['mbox#1', 'banner#0', 'about#2', 'fileicon#0', 'fileicon#1', 'select#0']
const helper = fs.existsSync(HELPER) ? require(HELPER) : {}
const checker = require(CHECKER)
function api(name, object = helper) {
  assert.equal(typeof object[name], 'function', `missing webref import API: ${name}`)
  return object[name]
}
function write(file, bytes) {
  fs.mkdirSync(path.dirname(file), { recursive: true })
  fs.writeFileSync(file, bytes)
}
function json(file, value) { write(file, JSON.stringify(value, null, 2) + '\n') }

function crc(bytes) {
  let n = 0xffffffff
  for (const b of bytes) {
    n ^= b
    for (let i = 0; i < 8; i++) n = (n >>> 1) ^ ((n & 1) ? 0xedb88320 : 0)
  }
  return (n ^ 0xffffffff) >>> 0
}
function chunk(type, bytes) {
  const tag = Buffer.from(type), out = Buffer.alloc(bytes.length + 12)
  out.writeUInt32BE(bytes.length, 0); tag.copy(out, 4); bytes.copy(out, 8)
  out.writeUInt32BE(crc(Buffer.concat([tag, bytes])), bytes.length + 8)
  return out
}
function rawPng(width, height, raw, { channels = 3, end = true, idat, header } = {}) {
  const h = Buffer.alloc(13)
  h.writeUInt32BE(width, 0); h.writeUInt32BE(height, 4)
  h[8] = 8; h[9] = channels === 4 ? 6 : 2
  if (header) header(h)
  return Buffer.concat([
    Buffer.from('89504e470d0a1a0a', 'hex'), chunk('IHDR', h),
    chunk('IDAT', idat || zlib.deflateSync(raw)), ...(end ? [chunk('IEND', Buffer.alloc(0))] : []),
  ])
}
function image(width = 960, height = 560, rects = [], channels = 3) {
  const raw = Buffer.alloc((width * channels + 1) * height)
  for (let y = 0; y < height; y++) for (let x = 0; x < width; x++) {
    const i = y * (width * channels + 1) + 1 + x * channels
    raw[i] = 19; raw[i + 1] = 19; raw[i + 2] = 20
    if (channels === 4) raw[i + 3] = 255
  }
  for (const [x, y, w, h, color] of rects) {
    for (let yy = y; yy < Math.min(y + h, height); yy++) for (let xx = x; xx < Math.min(x + w, width); xx++) {
      const i = yy * (width * channels + 1) + 1 + xx * channels
      for (let c = 0; c < 3; c++) raw[i + c] = color[c]
    }
  }
  return rawPng(width, height, raw, { channels })
}
const RECTS = {
  'mbox#1': [[280, 80, 400, 260, [37, 37, 40]], [300, 130, 80, 24, [208, 48, 80]]],
  'banner#0': [[0, 0, 960, 32, [255, 243, 205]]],
  'about#2': [[250, 80, 460, 320, [37, 37, 40]], [270, 110, 100, 20, [240, 240, 240]]],
  'fileicon#0': [[10, 10, 10, 6, [97, 175, 239]]],
  'fileicon#1': [[10, 10, 6, 6, [109, 128, 134]]],
  'select#0': [[64, 72, 80, 12, [240, 240, 240]]],
}
let pngs
function pixels() {
  if (!pngs) pngs = Object.fromEntries(FRAME_NAMES.map((key) => [key, image(960, 560, RECTS[key], 4)]))
  return pngs
}

// A real Node fixture builder, not a browser or a stub of the importer. All inputs
// and generated artifacts live in this test's new target subtree.
function fixture() {
  const root = fs.mkdtempSync(path.join(RUN, 'project-'))
  const files = {
    'ui/src/Fixture.vue': '<template><div>synthetic source A</div></template>',
    'ui/src/styles.css': 'body { margin: 0; color: #eee; }',
    'ui/native/entries/ui.js': '// synthetic native scene contract',
    'ui/package.json': '{"name":"synthetic-webref-fixture"}',
    'ui/package-lock.json': '{"lockfileVersion":3}',
    'ui/tsconfig.json': '{"compilerOptions":{"target":"ES2022","module":"ESNext"}}',
    'ui/node_modules/fixture-package/index.js': '// installed dependency A',
    'packages/crabpad-sdk/crabpad/reference/check-webref.cjs': '// synthetic predicate source A',
    'packages/crabpad-sdk/crabpad/lib/webref-browser-results.cjs': '// synthetic import tool source A',
    'packages/crabpad-sdk/build/ui-build-plugins.cjs': '// synthetic build plugin A',
    'packages/crabpad-sdk/vue-native/vue-native.js': '// synthetic native adapter A',
    'packages/crabpad-sdk/crabpad/reference/webref/entries/harness.js': '// synthetic harness A',
  }
  for (const scene of ['mbox', 'banner', 'about', 'fileicon', 'select']) files[`packages/crabpad-sdk/crabpad/reference/webref/entries/${scene}.js`] = `// synthetic ${scene} entry`
  for (const [file, bytes] of Object.entries(files)) write(path.join(root, file), bytes)
  write(path.join(root, 'packages/crabpad-sdk/crabpad/reference/build-webref.cjs'), `
const fs = require('node:fs'), path = require('node:path')
const root = path.resolve(__dirname, '../../../..')
for (const scene of ['mbox', 'banner', 'about', 'fileicon', 'select']) {
  const dir = path.join(root, 'target/webref', scene)
  fs.mkdirSync(dir, {recursive:true})
  fs.writeFileSync(path.join(dir, 'index.js'), '// SYNTHETIC; not browser evidence\\n' + JSON.stringify(fs.readFileSync(path.join(root, 'ui/src/Fixture.vue'), 'utf8')))
  fs.writeFileSync(path.join(dir, 'index.css'), fs.readFileSync(path.join(root, 'ui/src/styles.css')))
  fs.writeFileSync(path.join(dir, 'index.html'), '<!doctype html><meta charset=utf-8>\\n<link rel=stylesheet href=./index.css>\\n<div id=app></div>\\n<script src=./index.js onerror="void 0"></script>')
}
`)
  return { root, captureRoot: path.join(root, 'target/capture'), webrefDir: path.join(root, 'target/webref') }
}
function prepareFixtureCapture(options) {
  // The real synchronous preparer reads process.env and its builder inherits it.
  // Bind only their target; keep all compiler-override and seal checks in force.
  const previous = process.env.CARGO_TARGET_DIR
  try {
    process.env.CARGO_TARGET_DIR = path.join(options.root, 'target')
    return api('prepareBrowserCapture')(options)
  } finally {
    if (previous === undefined) delete process.env.CARGO_TARGET_DIR
    else process.env.CARGO_TARGET_DIR = previous
  }
}
function prepare(f = fixture()) {
  const result = prepareFixtureCapture({ ...f, runId: 'synthetic-node-import-contract', baseUrl: 'http://127.0.0.1:43199/capture/' })
  const manifestPath = path.join(f.captureRoot, 'capture-manifest.json')
  const manifest = JSON.parse(fs.readFileSync(manifestPath, 'utf8'))
  return { ...f, result, manifestPath, manifest }
}
function capture(f = prepare()) {
  const m = f.manifest, capturedAt = new Date().toISOString()
  const index = {
    schemaVersion: 1, kind: 'webref-browser-results', manifest: 'capture-manifest.json',
    manifestHash: sha(fs.readFileSync(f.manifestPath)), runId: m.runId,
    sourceHash: m.sourceHash, browserSourceHash: m.browserSourceHash, browserBuildHash: m.browserBuildHash,
    provenance: { collector: 'official-browser-use', browser: 'SYNTHETIC NODE FIXTURE; NOT browser evidence', capturedAt },
    results: m.frames.map((frame) => {
      const page = m.pages.find((p) => p.scene === frame.scene)
      const bytes = pixels()[`${frame.scene}#${frame.frame}`]
      write(path.join(f.captureRoot, frame.image), bytes)
      return {
        schemaVersion: 1, runId: m.runId, sourceHash: m.sourceHash,
        browserSourceHash: m.browserSourceHash, browserBuildHash: m.browserBuildHash,
        browserHtmlHash: page.browserHtmlHash, browserJsHash: page.browserJsHash, browserCssHash: page.browserCssHash,
        scene: frame.scene, frame: frame.frame, image: frame.image, imageHash: sha(bytes),
        viewport: { width: 960, height: 560 }, dpi: 1,
        pageUrl: frame.url, title: `webref ${frame.scene}#${frame.frame}`, capturedAt, errors: [],
      }
    }),
  }
  const file = path.join(f.captureRoot, 'browser-results.json')
  json(file, index)
  return { ...f, file, index }
}
function read(f) { return api('readBrowserResults')(f.file, { root: f.root, webrefDir: f.webrefDir }) }
function mutateIndex(f, change) { change(f.index); json(f.file, f.index) }
function mutateManifest(f, change) {
  change(f.manifest); json(f.manifestPath, f.manifest)
  mutateIndex(f, (index) => { index.manifestHash = sha(fs.readFileSync(f.manifestPath)) })
}
function replaceImage(f, number, bytes) {
  write(path.join(f.captureRoot, f.index.results[number].image), bytes)
  mutateIndex(f, (index) => { index.results[number].imageHash = sha(bytes) })
}

// One real baseline per file: prepareBrowserCapture (builder subprocess, seals, SRI pages)
// followed by the six synthetic PNGs and the envelope. Every reader case below clones that
// directory instead of re-running the builder. The clone rebinds the two fields the reader
// pins to the absolute location (manifest.captureRoot, then index.manifestHash) and refreshes
// the capture timestamps, exactly as mutateManifest already does for edited manifests. All
// files stay on disk and are still read/hashed/decoded by the real readBrowserResults.
// Preparation rejection paths, the vm runner cases and the R5/CLI cases keep real subprocesses.
let base
before(() => { base = capture() })
function fresh() {
  assert.ok(base, 'baseline capture must exist before cloning')
  const root = fs.mkdtempSync(path.join(RUN, 'project-'))
  fs.cpSync(base.root, root, { recursive: true })
  const captureRoot = path.join(root, 'target/capture'), webrefDir = path.join(root, 'target/webref')
  const manifestPath = path.join(captureRoot, 'capture-manifest.json')
  const manifest = JSON.parse(fs.readFileSync(manifestPath, 'utf8')), file = path.join(captureRoot, 'browser-results.json')
  const index = JSON.parse(fs.readFileSync(file, 'utf8'))
  const f = { root, captureRoot, webrefDir, result: manifest, manifestPath, manifest, file, index }
  mutateManifest(f, (m) => { m.captureRoot = captureRoot })
  const capturedAt = new Date().toISOString()
  mutateIndex(f, (v) => { v.provenance.capturedAt = capturedAt; for (const record of v.results) record.capturedAt = capturedAt })
  return f
}

test('webref import APIs are inert and the six frames come from the current checker contract', () => {
  api('main', checker); api('compareCaptures', checker); api('prepareBrowserCapture'); api('readBrowserResults')
  assert.deepEqual(checker.SHOTS.map((s) => `${s.scene}#${s.frame}`), FRAME_NAMES)
  assert.equal(checker.SHOTS.reduce((n, s) => n + s.invariants.length, 0), 12)
})

test('preparation freshly builds, seals source/dependencies and SRI-bound pages in a new manifest-bound root', () => {
  const f = prepare(), m = f.manifest
  assert.equal(m.schemaVersion, 1)
  assert.equal(m.kind, 'webref-browser-capture')
  assert.equal(m.captureRoot, f.captureRoot)
  assert.deepEqual(m.viewport, { width: 960, height: 560 }); assert.equal(m.dpi, 1)
  assert.deepEqual(m.frames.map((s) => `${s.scene}#${s.frame}`), FRAME_NAMES)
  for (const field of ['sourceHash', 'browserSourceHash', 'browserBuildHash']) assert.match(m[field], /^[a-f0-9]{64}$/)
  assert.ok(m.sources.some((s) => s.path === 'ui/src/Fixture.vue'))
  assert.ok(m.inputs.some((s) => s.path === 'ui/node_modules/fixture-package/index.js'))
  assert.equal(m.buildFiles.length, 15)
  for (const page of m.pages) {
    const html = fs.readFileSync(path.join(f.captureRoot, page.html), 'utf8')
    assert.equal(sha(html), page.browserHtmlHash)
    assert.ok(html.includes(`./index.js?v=${page.browserJsHash}`))
    assert.ok(html.includes(`./index.css?v=${page.browserCssHash}`))
    for (const ext of ['js', 'css']) {
      const bytes = fs.readFileSync(path.join(f.captureRoot, 'pages', page.scene, `index.${ext}`))
      assert.ok(html.includes('integrity="sha256-' + createHash('sha256').update(bytes).digest('base64') + '"'))
    }
    assert.match(html, /id="webref-build"/)
    assert.ok(html.includes(m.browserSourceHash))
  }
  const template = path.join(f.captureRoot, 'browser-results.template.json')
  const pending = JSON.parse(fs.readFileSync(template, 'utf8'))
  assert.equal(pending.results.length, 6)
  for (const result of pending.results) {
    assert.equal(result.viewport, null, 'do not manufacture measured viewport in a template')
    assert.equal(result.dpi, null, 'do not manufacture actual browser DPR')
    assert.equal(result.imageHash, null)
  }
  assert.throws(() => api('readBrowserResults')(template, { root: f.root }), /provenance|capture|viewport|DPR|dpi/i)
  assert.throws(() => prepareFixtureCapture(f), /empty|exist/i)
})

test('preparation rejects non-target roots, linked roots and sources that change during the real build', () => {
  const outside = fixture()
  assert.throws(() => prepareFixtureCapture({ ...outside, captureRoot: path.join(outside.root, 'outside') }), /target/i)
  const f = fixture()
  fs.appendFileSync(path.join(f.root, 'packages/crabpad-sdk/crabpad/reference/build-webref.cjs'), "\nfs.appendFileSync(path.join(root, 'ui/src/Fixture.vue'), ' changed-during-build')\n")
  assert.throws(() => prepareFixtureCapture(f), /source.*changed.*build/i)
  assert.equal(fs.existsSync(path.join(f.captureRoot, 'capture-manifest.json')), false, 'failed preparation cannot publish a seal')
})

test('preparation refuses stale artifacts left by a builder that exits successfully without rebuilding', () => {
  const f = prepare()
  write(path.join(f.root, 'packages/crabpad-sdk/crabpad/reference/build-webref.cjs'), '// successful no-op; old artifacts must not receive a new seal\n')
  const captureRoot = path.join(f.root, 'target/second-capture')
  assert.throws(() => prepareFixtureCapture({ ...f, captureRoot }), /fresh|rebuilt|stale|build.*write/i)
  assert.equal(fs.existsSync(path.join(captureRoot, 'capture-manifest.json')), false)
})

test('preparation follows a linked capture root laid out by the user (mainstream path policy)', () => {
  const f = fixture(), real = path.join(f.root, 'target/real-capture')
  fs.mkdirSync(real, { recursive: true })
  fs.symlinkSync(real, f.captureRoot, process.platform === 'win32' ? 'junction' : 'dir')
  // Ancestors are the user's filesystem; only linked leaves and entries inside the tree are refused.
  prepareFixtureCapture(f)
  assert.equal(fs.existsSync(path.join(real, 'capture-manifest.json')), true, 'the capture landed through the junction')
})

test('reader verifies all six actual PNG bytes and preserves supplied provenance without inventing capabilities', () => {
  const f = fresh(), result = read(f)
  assert.equal(result.runId, f.index.runId)
  assert.equal(result.fileHash, sha(fs.readFileSync(f.file)))
  assert.equal(result.manifestHash, f.index.manifestHash)
  assert.deepEqual(result.provenance, f.index.provenance)
  assert.equal(result.images.size, 6)
  for (const key of FRAME_NAMES) {
    const img = result.images.get(key)
    assert.equal(img.w, 960); assert.equal(img.h, 560); assert.equal(img.ch, 4)
  }
  assert.deepEqual(result.results, f.index.results, 'never fill missing fields from the manifest')
})

test('reader refuses arbitrary envelopes, absent manifests, unreadable JSON and linked manifest files', () => {
  api('readBrowserResults')
  const f = fresh()
  assert.throws(() => api('readBrowserResults')(path.join(f.captureRoot, 'absent.json'), { root: f.root }), /read|ENOENT|missing/i)
  const arbitrary = path.join(f.captureRoot, 'arbitrary.json')
  json(arbitrary, { schemaVersion: 1, results: f.index.results })
  assert.throws(() => api('readBrowserResults')(arbitrary, { root: f.root }), /manifest|kind/i)
  write(arbitrary, '{broken')
  assert.throws(() => api('readBrowserResults')(arbitrary, { root: f.root }), /JSON/i)
  fs.linkSync(f.manifestPath, path.join(f.captureRoot, 'manifest-hardlink'))
  assert.throws(() => read(f), /link/i)
})

const badRecords = [
  ['schema', (v) => { v.schemaVersion = 2 }, /schemaVersion/i],
  ['manifest hash', (v) => { v.manifestHash = '0'.repeat(64) }, /manifestHash/i],
  ['manifest traversal', (v) => { v.manifest = '../capture-manifest.json' }, /manifest|path/i],
  ['run mismatch', (v) => { v.runId = 'old-run' }, /runId/i],
  ['source mismatch', (v) => { v.sourceHash = '0'.repeat(64) }, /sourceHash/i],
  ['browser source mismatch', (v) => { v.browserSourceHash = '0'.repeat(64) }, /browserSourceHash/i],
  ['build mismatch', (v) => { v.browserBuildHash = '0'.repeat(64) }, /browserBuildHash/i],
  ['missing provenance', (v) => { delete v.provenance }, /provenance/i],
  ['wrong collector', (v) => { v.provenance.collector = 'shell-headless' }, /collector/i],
  ['missing browser', (v) => { v.provenance.browser = '' }, /browser/i],
  ['old capture', (v) => { v.results[0].capturedAt = '2000-01-01T00:00:00.000Z' }, /capturedAt|stale/i],
  ['index error', (v) => { v.error = 'PAGE-ERROR synthetic' }, /PAGE-ERROR/],
  ['index errors', (v) => { v.errors = ['PAGE-ERROR synthetic'] }, /PAGE-ERROR/],
  ['malformed errors', (v) => { v.errors = 'PAGE-ERROR' }, /error/i],
  ['no results', (v) => { v.results = [] }, /missing|frame|coverage/i],
  ['missing frame', (v) => { v.results.pop() }, /missing|frame|coverage/i],
  ['duplicate frame', (v) => { v.results.push(v.results[0]) }, /duplicate/i],
  ['extra frame', (v) => { v.results[0].scene = 'unknown' }, /frame|scene/i],
  ['string frame', (v) => { v.results[0].frame = '1' }, /frame/i],
  ['null frame', (v) => { v.results[0] = null }, /envelope|frame/i],
  ['record run', (v) => { v.results[0].runId = 'old-run' }, /runId/i],
  ['record schema', (v) => { v.results[0].schemaVersion = 2 }, /schemaVersion/i],
  ['record sourceHash', (v) => { v.results[0].sourceHash = '0'.repeat(64) }, /sourceHash/i],
  ['record build', (v) => { v.results[0].browserBuildHash = '0'.repeat(64) }, /browserBuildHash/i],
  ['missing record errors', (v) => { delete v.results[0].errors }, /errors/i],
  ['invalid record timestamp', (v) => { v.results[0].capturedAt = 'not-a-time' }, /capturedAt/i],
  ['future capture', (v) => { v.results[0].capturedAt = '2999-01-01T00:00:00.000Z' }, /capturedAt|future/i],
  ['old provenance timestamp', (v) => { v.provenance.capturedAt = '2000-01-01T00:00:00.000Z' }, /capturedAt|stale/i],
  ['record source', (v) => { v.results[0].browserSourceHash = '0'.repeat(64) }, /browserSourceHash/i],
  ['record JS', (v) => { v.results[0].browserJsHash = '0'.repeat(64) }, /browserJsHash/i],
  ['record CSS', (v) => { v.results[0].browserCssHash = '0'.repeat(64) }, /browserCssHash/i],
  ['record HTML', (v) => { v.results[0].browserHtmlHash = '0'.repeat(64) }, /browserHtmlHash/i],
  ['record error', (v) => { v.results[0].errors = ['RENDER-ERROR synthetic'] }, /RENDER-ERROR/],
  ['wrong width', (v) => { v.results[0].viewport.width = 959 }, /viewport/i],
  ['wrong height', (v) => { v.results[0].viewport.height = 559 }, /viewport/i],
  ['missing viewport', (v) => { delete v.results[0].viewport }, /viewport/i],
  ['DPR 1.5', (v) => { v.results[0].dpi = 1.5 }, /DPR|dpi/i],
  ['DPR 2', (v) => { v.results[0].dpi = 2 }, /DPR|dpi/i],
  ['string DPR', (v) => { v.results[0].dpi = '1' }, /DPR|dpi/i],
  ['wrong loaded URL', (v) => { v.results[0].pageUrl = 'http://127.0.0.1:43199/old/index.html?frame=1' }, /pageUrl/i],
  ['wrong ready title', (v) => { v.results[0].title = 'loading' }, /title/i],
  ['image traversal', (v) => { v.results[0].image = '../outside.png' }, /image|path/i],
  ['absolute image', (v) => { v.results[0].image = 'C:/outside.png' }, /image|path/i],
  ['unbound image', (v) => { v.results[0].image = v.results[1].image }, /image/i],
  ['PNG hash', (v) => { v.results[0].imageHash = '0'.repeat(64) }, /imageHash/i],
]
for (const [label, change, reason] of badRecords) test(`reader fail-closed: ${label}`, () => {
  const f = fresh(); mutateIndex(f, change)
  assert.throws(() => read(f), reason, label)
})

test('current sources and installed dependency bytes invalidate old captures even if supplied seals agree with each other', () => {
  for (const source of ['ui/src/Fixture.vue', 'packages/crabpad-sdk/crabpad/reference/webref/entries/harness.js', 'packages/crabpad-sdk/crabpad/reference/build-webref.cjs', 'packages/crabpad-sdk/build/ui-build-plugins.cjs', 'packages/crabpad-sdk/vue-native/vue-native.js', 'ui/node_modules/fixture-package/index.js']) {
    const f = fresh()
    fs.appendFileSync(path.join(f.root, source), '\n// changed after capture')
    assert.throws(() => read(f), /sourceHash|browserSourceHash|source.*mismatch/i, source)
  }
})

test('source and dependency additions/removals invalidate captures instead of trusting a caller-selected list', () => {
  for (const relative of ['ui/src/Added.vue', 'ui/node_modules/fixture-package/added.js']) {
    const f = fresh(); write(path.join(f.root, relative), '// added after seal')
    assert.throws(() => read(f), /source|input|seal/i, relative)
  }
  const f = fresh(); fs.unlinkSync(path.join(f.root, 'ui/src/Fixture.vue'))
  assert.throws(() => read(f), /source|read|ENOENT/i)
})

test('all current build outputs and sealed page copies are checked, not merely the fixture source hash', () => {
  for (const ext of ['html', 'js', 'css']) for (const where of ['live', 'snapshot']) {
    const f = fresh()
    const file = where === 'live' ? path.join(f.webrefDir, 'select', `index.${ext}`) : path.join(f.captureRoot, 'pages/select', `index.${ext}`)
    fs.appendFileSync(file, '\n/* changed build artifact */')
    assert.throws(() => read(f), /build|artifact|Hash|seal/i, `${where} ${ext}`)
  }
})

test('manifest root, complete source/build lists, frame contract and dimensions cannot be edited into a smaller PASS', () => {
  for (const [label, change] of [
    ['root', (m) => { m.captureRoot += '-other' }],
    ['sources', (m) => { m.sources.pop() }],
    ['inputs', (m) => { m.inputs = [] }],
    ['buildFiles', (m) => { m.buildFiles.pop() }],
    ['frames', (m) => { m.frames.pop() }],
    ['image', (m) => { m.frames[0].image = '../outside.png' }],
    ['viewport', (m) => { m.viewport.width = 959 }],
    ['dpi', (m) => { m.dpi = 2 }],
    ['page', (m) => { m.pages[0].html = '../index.html' }],
  ]) {
    const f = fresh(); mutateManifest(f, change)
    assert.throws(() => read(f), /root|source|input|build|frame|image|viewport|dpi|DPR|page|manifest/i, label)
  }
})

test('missing, non-file and hardlinked images are rejected before pixel comparison; linked ancestors are followed', () => {
  for (const variant of ['missing', 'directory', 'hardlink', 'parent-link', 'root-link']) {
    const f = fresh(), imageFile = path.join(f.captureRoot, f.index.results[0].image)
    if (variant === 'missing') fs.unlinkSync(imageFile)
    if (variant === 'directory') { fs.unlinkSync(imageFile); fs.mkdirSync(imageFile) }
    if (variant === 'hardlink') fs.linkSync(imageFile, path.join(f.root, 'target/image-alias.png'))
    if (variant === 'parent-link') {
      const original = path.dirname(imageFile), moved = path.join(f.root, 'target/capture-images')
      fs.renameSync(original, moved)
      fs.symlinkSync(moved, original, process.platform === 'win32' ? 'junction' : 'dir')
    }
    if (variant === 'root-link') {
      const moved = path.join(f.root, 'target/capture-real')
      fs.renameSync(f.captureRoot, moved)
      fs.symlinkSync(moved, f.captureRoot, process.platform === 'win32' ? 'junction' : 'dir')
    }
    // Mainstream path policy: linked ancestors are the user's layout and are followed; leaf checks stay.
    if (variant === 'parent-link' || variant === 'root-link') assert.equal(read(f).images.size, 6, variant)
    else assert.throws(() => read(f), /read|missing|ENOENT|file|link/i, variant)
  }
})

test('valid PNGs with wrong physical dimensions still fail when claimed viewport and DPR are correct', () => {
  for (const [width, height] of [[959, 560], [960, 559], [1920, 1120]]) {
    const f = fresh(); replaceImage(f, 0, image(width, height))
    assert.throws(() => read(f), /dimensions|960.*560|size/i, `${width}x${height}`)
  }
})

test('PNG parser rejects corruption even after the envelope image hash is updated', () => {
  const raw = Buffer.alloc((960 * 3 + 1) * 560)
  const good = rawPng(960, 560, raw)
  const badSignature = Buffer.from(good); badSignature[7] = 0
  const badCrc = Buffer.from(good); badCrc[29] ^= 1
  const badFilter = Buffer.from(raw); badFilter[0] = 5
  for (const [label, bytes] of [
    ['signature', badSignature], ['CRC', badCrc], ['truncated chunk', good.subarray(0, good.length - 3)],
    ['missing IEND', rawPng(960, 560, raw, { end: false })],
    ['trailing bytes', Buffer.concat([good, Buffer.from('junk')])],
    ['short rows', rawPng(960, 560, raw.subarray(0, raw.length - 1))],
    ['extra rows', rawPng(960, 560, Buffer.concat([raw, Buffer.from([0])]))],
    ['invalid filter', rawPng(960, 560, badFilter)],
    ['bad zlib', rawPng(960, 560, raw, { idat: Buffer.from('not deflate') })],
    ['compressed trailing bytes', rawPng(960, 560, raw, { idat: Buffer.concat([zlib.deflateSync(raw), Buffer.from('junk')]) })],
    ['unsupported compression', rawPng(960, 560, raw, { header: (h) => { h[10] = 1 } })],
    ['zero width', rawPng(0, 560, raw)],
    ['oversize header', rawPng(0x7fffffff, 560, raw)],
  ]) {
    const f = fresh(); replaceImage(f, 0, bytes)
    assert.throws(() => read(f), /PNG|CRC|filter|zlib|inflate|dimensions|size|rows|data|chunk|trailing|length/i, label)
  }
})

test('review R1: effective TypeScript configs and inherited dependency overrides cannot bypass the input seal', () => {
  const f = fresh()
  json(path.join(f.root, 'ui/tsconfig.json'), { compilerOptions: { target: 'ES2020', paths: { selected: ['./src/Fixture.vue'] } } })
  assert.throws(() => read(f), /source|input|config|seal/i, 'a config-only edit must invalidate a capture')
  for (const name of ['tsconfig.json', 'packages/crabpad-sdk/tsconfig.json', 'ui/src/tsconfig.json', 'ui/src/tsconfig.base.json']) {
    const changed = fresh()
    json(path.join(changed.root, name), { compilerOptions: { jsxFactory: 'h' } })
    assert.throws(() => read(changed), /source|input|config|seal/i, name)
  }
  for (const name of ['CRABPAD_NODE_MODULES', 'NODE_PATH', 'NODE_OPTIONS', 'ESBUILD_BINARY_PATH']) {
    const previous = process.env[name], changed = fixture()
    try {
      process.env[name] = name === 'NODE_OPTIONS' ? '--conditions=unsealed' : path.join(changed.root, 'alternate-inputs')
      assert.throws(() => prepareFixtureCapture(changed), /override|environment|input|config/i, name)
      assert.equal(fs.existsSync(changed.captureRoot), false, `${name}: reject before creating output`)
    } finally {
      if (previous === undefined) delete process.env[name]
      else process.env[name] = previous
    }
  }
})

test('review R1: config inheritance or external resolution outside the supported capture boundary fails before building', () => {
  for (const config of [
    { extends: '../external-config.json' },
    { references: [{ path: '../external-project' }] },
    { compilerOptions: { baseUrl: '../outside' } },
    { compilerOptions: { paths: { selected: ['../outside/selected.ts'] } } },
  ]) {
    const f = fixture()
    json(path.join(f.root, 'ui/tsconfig.json'), config)
    json(path.join(f.root, 'external-config.json'), { compilerOptions: { target: 'ES2020' } })
    assert.throws(() => prepareFixtureCapture(f), /extends|config|resolution/i)
    assert.equal(fs.existsSync(f.webrefDir), false)
  }
})

test('review R1: alternative ancestor package roots cannot shadow the sealed installation', () => {
  for (const relative of ['node_modules/shadow/package.json', 'packages/crabpad-sdk/crabpad/node_modules/shadow/package.json', 'ui/src/nested/node_modules/shadow/package.json']) {
    const f = fresh()
    json(path.join(f.root, relative), { name: 'shadow' })
    assert.throws(() => read(f), /source|input|installation|seal/i, relative)
  }
})

test('review R2 (mainstream path policy): junctions in the output layout are followed, the builder runs and writes land through the link', () => {
  for (const variant of ['capture-parent', 'scene', 'build-parent']) {
    const f = fixture(), redirected = path.join(f.root, 'redirected')
    fs.mkdirSync(redirected, { recursive: true })
    const marker = path.join(f.root, 'builder-ran')
    fs.appendFileSync(path.join(f.root, 'packages/crabpad-sdk/crabpad/reference/build-webref.cjs'), `\nfs.writeFileSync(${JSON.stringify(marker)}, 'ran')\n`)
    const link = variant === 'capture-parent' ? path.join(f.root, 'target/linked') : variant === 'scene' ? path.join(f.webrefDir, 'mbox') : f.webrefDir
    fs.mkdirSync(path.dirname(link), { recursive: true })
    fs.symlinkSync(redirected, link, process.platform === 'win32' ? 'junction' : 'dir')
    if (variant === 'capture-parent') f.captureRoot = path.join(link, 'new-capture')
    // Ancestors are the user's layout (junctioned target/ is legitimate); only linked leaves are refused.
    prepareFixtureCapture(f)
    assert.equal(fs.existsSync(marker), true, `${variant}: the builder ran`)
    assert.ok(fs.readdirSync(redirected).length > 0, `${variant}: writes landed through the junction`)
  }
})

test('review R3: invalid raw chunk names and unsupported palette or transparency metadata are rejected', () => {
  const raw = Buffer.alloc((960 * 3 + 1) * 560), good = rawPng(960, 560, raw)
  const highBit = Buffer.from(good)
  for (let i = 12; i < 16; i++) highBit[i] |= 0x80
  highBit.writeUInt32BE(crc(highBit.subarray(12, 29)), 29)
  for (const [label, bytes] of [
    ['high-bit IHDR', highBit],
    ['non-letter type', Buffer.concat([good.subarray(0, 33), chunk('tEX1', Buffer.alloc(0)), good.subarray(33)])],
    ['reserved lowercase bit', Buffer.concat([good.subarray(0, 33), chunk('texT', Buffer.alloc(0)), good.subarray(33)])],
    ['invalid palette', Buffer.concat([good.subarray(0, 33), chunk('PLTE', Buffer.from([1])), good.subarray(33)])],
    ['RGB transparency', Buffer.concat([good.subarray(0, 33), chunk('tRNS', Buffer.alloc(6)), good.subarray(33)])],
    ['animation control', Buffer.concat([good.subarray(0, 33), chunk('acTL', Buffer.alloc(8)), good.subarray(33)])],
  ]) {
    const f = fresh(); replaceImage(f, 0, bytes)
    assert.throws(() => read(f), /PNG|chunk|palette|transparen|format/i, label)
  }
})

test('review R3: screenshot PNG metadata is either validated neutral metadata or rejected', () => {
  const good = image(960, 560, RECTS['mbox#1'], 4)
  for (const [type, payload] of [
    ['gAMA', Buffer.from([0, 1, 134, 160])],
    ['gAMA', Buffer.from([1])],
    ['sRGB', Buffer.from([4])],
    ['cHRM', Buffer.alloc(32)],
    ['eXIf', Buffer.from('orientation payload')],
    ['sBIT', Buffer.from([4, 4, 4, 4])],
    ['bKGD', Buffer.alloc(6)],
  ]) {
    const f = fresh()
    replaceImage(f, 0, Buffer.concat([good.subarray(0, 33), chunk(type, payload), good.subarray(33)]))
    assert.throws(() => read(f), /PNG|chunk|metadata/i, type)
  }
  for (const payload of [Buffer.alloc(8), Buffer.from([0, 0, 0, 1, 0, 0, 0, 1, 2])]) {
    const f = fresh()
    replaceImage(f, 0, Buffer.concat([good.subarray(0, 33), chunk('pHYs', payload), good.subarray(33)]))
    assert.throws(() => read(f), /PNG|chunk|metadata/i, 'invalid physical metadata')
  }
})

test('review R3: neutral physical metadata remains accepted and duplicate/late copies are refused', () => {
  const good = image(960, 560, RECTS['mbox#1'], 4), phys = chunk('pHYs', Buffer.from([0, 0, 14, 196, 0, 0, 14, 196, 1]))
  const f = fresh()
  replaceImage(f, 0, Buffer.concat([good.subarray(0, 33), phys, good.subarray(33)]))
  assert.equal(read(f).images.size, 6)
  for (const bytes of [
    Buffer.concat([good.subarray(0, 33), phys, phys, good.subarray(33)]),
    Buffer.concat([good.subarray(0, -12), phys, good.subarray(-12)]),
  ]) {
    const bad = fresh(); replaceImage(bad, 0, bytes)
    assert.throws(() => read(bad), /PNG|chunk|metadata/i)
  }
})

test('review R4: invisible RGBA pixels fail ingestion before any native execution', () => {
  for (const alpha of [0, 254]) {
    const f = capture(), channels = 4, stride = 960 * channels, raw = Buffer.alloc((stride + 1) * 560)
    const decoded = api('decodePng')('synthetic', pixels()['mbox#1'])
    for (let y = 0; y < 560; y++) {
      decoded.px.copy(raw, y * (stride + 1) + 1, y * stride, (y + 1) * stride)
      for (let x = 0; x < 960; x++) raw[y * (stride + 1) + 1 + x * channels + 3] = alpha
    }
    replaceImage(f, 0, rawPng(960, 560, raw, { channels }))
    const r = runner(f), result = r.run(['--browser-results', f.file])
    assert.equal(result.code, 1, `alpha=${alpha} cannot pass visual comparison`)
    assert.equal(r.calls.length, 0, 'reject unsupported transparency before native runs')
    assert.match(result.logs, /opaque|alpha|transparen/i)
  }
})

test('review R4: public comparator also rejects transparent native or browser images without shrinking invariants', () => {
  for (const side of ['native', 'browser']) {
    const f = fresh(), imported = read(f), nativeDir = nativeFiles(f), frame = imported.images.get('mbox#1')
    const stride = frame.w * frame.ch, raw = Buffer.alloc((stride + 1) * frame.h)
    for (let y = 0; y < frame.h; y++) {
      frame.px.copy(raw, y * (stride + 1) + 1, y * stride, (y + 1) * stride)
      for (let x = 0; x < frame.w; x++) raw[y * (stride + 1) + 1 + x * frame.ch + 3] = 0
    }
    const bytes = rawPng(frame.w, frame.h, raw, { channels: frame.ch })
    if (side === 'native') write(path.join(nativeDir, checker.SHOTS[0].nativeFile), bytes)
    else imported.images.set('mbox#1', api('decodePng')('synthetic invisible', bytes))
    const logs = [], result = checker.compareCaptures({ nativeDir, browserImages: imported.images, log: line => logs.push(line) })
    assert.equal(result.pass + result.fail, 12)
    assert.equal(result.fail, 3, `${side}: every affected invariant is a failure`)
    assert.match(logs.join('\n'), /opaque|alpha|transparen/i)
  }
})

test('review R5: absent browser results fail before any shell browser or native collection', () => {
  const r = runner(prepare()), result = r.run(['--skip-build'])
  assert.equal(result.code, 1)
  assert.equal(r.calls.length, 0)
  assert.match(result.logs, /browser-results|官方.*采集|official/i)
  assert.match(result.logs, /verdict: FAIL/)
})

test('strict decoder preserves RGB/RGBA pixels through all five legal PNG filters', () => {
  const decode = api('decodePng')
  for (const channels of [3, 4]) {
    const width = 7, height = 5, stride = width * channels
    const expected = Buffer.from(Array.from({ length: stride * height }, (_, i) => (i * 37 + 19) & 255))
    const raw = Buffer.alloc((stride + 1) * height)
    for (let y = 0; y < height; y++) {
      raw[y * (stride + 1)] = y
      for (let x = 0; x < stride; x++) {
        const a = x >= channels ? expected[y * stride + x - channels] : 0
        const b = y ? expected[(y - 1) * stride + x] : 0
        const c = y && x >= channels ? expected[(y - 1) * stride + x - channels] : 0
        const pa = Math.abs(b - c), pb = Math.abs(a - c), pc = Math.abs(a + b - 2 * c)
        const prediction = [0, a, b, (a + b) >> 1, pa <= pb && pa <= pc ? a : pb <= pc ? b : c][y]
        raw[y * (stride + 1) + 1 + x] = (expected[y * stride + x] - prediction) & 255
      }
    }
    const file = path.join(RUN, `filters-${channels}.png`)
    write(file, rawPng(width, height, raw, { channels }))
    const decoded = decode(file)
    assert.equal(decoded.ch, channels); assert.deepEqual(decoded.px, expected)
    assert.deepEqual(checker.decodePng(file), decoded, 'existing PNG export must use the same decoder')
  }
})

function nativeFiles(f) {
  const nativeDir = path.join(f.webrefDir, 'native')
  for (const shot of checker.SHOTS) write(path.join(nativeDir, shot.nativeFile), pixels()[`${shot.scene}#${shot.frame}`])
  return nativeDir
}
function compare(f, imported = read(f)) {
  const logs = []
  const result = api('compareCaptures', checker)({ nativeDir: nativeFiles(f), browserImages: imported.images, log: (line) => logs.push(line) })
  return { ...result, logs: logs.join('\n') }
}

test('imported captures run the original twelve pixel/geometry predicates and do not turn a blank frame into PASS', () => {
  const f = fresh(), result = compare(f)
  assert.equal(result.pass, 12); assert.equal(result.fail, 0)
  for (let n = 0; n < 6; n++) {
    const bad = fresh(); replaceImage(bad, n, image())
    const failed = compare(bad)
    assert.ok(failed.fail > 0, FRAME_NAMES[n]); assert.match(failed.logs, /FAIL/)
    assert.match(failed.logs, new RegExp(FRAME_NAMES[n]))
  }
})

test('imported parity keeps x/y/w<=12 and h<=24; every axis fails independently just outside the old tolerance', () => {
  for (let axis = 0; axis < 4; axis++) for (const over of [0, 1]) {
    const f = fresh(), rect = [64, 72, 80, 12]
    rect[axis] += (axis === 3 ? 24 : 12) + over
    replaceImage(f, 5, image(960, 560, [[...rect, [240, 240, 240]]]))
    const result = compare(f)
    assert.equal(result.fail, over, `axis=${axis} over=${over}: ${result.logs}`)
    assert.match(result.logs, /parityΔ\(x,y,w,h\)/)
  }
})

test('text-band absolute minimum and diagnostics apply independently to both engines, including the observed 1340/1574 pair', () => {
  const base = RECTS['about#2'][1], card = RECTS['about#2'][0]
  const frame = (count) => image(960, 560, [card,
    [base[0], base[1], 100, Math.floor(count / 100), base[4]],
    [base[0], base[1] + Math.floor(count / 100), count % 100, 1, base[4]],
  ])
  for (const [nativeCount, browserCount, expectedFail] of [
    [1500, 1500, 0], [1500, 1499, 1], [1499, 1500, 1], [1574, 1339, 1], [1574, 1340, 1],
  ]) {
    const f = fresh(), imported = read(f), nativeDir = nativeFiles(f)
    write(path.join(nativeDir, 'ui-about-2.png'), frame(nativeCount))
    imported.images.set('about#2', api('decodePng')('synthetic text-band threshold', frame(browserCount)))
    const logs = []
    const result = api('compareCaptures', checker)({ nativeDir, browserImages: imported.images, log: (line) => logs.push(line) })
    assert.equal(result.pass + result.fail, 12)
    assert.equal(result.fail, expectedFail, `native=${nativeCount} browser=${browserCount}: ${logs.join('\n')}`)
    assert.match(logs.join('\n'), new RegExp(`native .*文字带=${nativeCount}${nativeCount >= 1500 ? '≥' : '<'}1500`))
    assert.match(logs.join('\n'), new RegExp(`web .*文字带=${browserCount}${browserCount >= 1500 ? '≥' : '<'}1500`))
  }
})

test('native missing/corrupt/mismatched outputs remain failures, not smaller successful comparison sets', () => {
  const f = fresh(), imported = read(f), nativeDir = nativeFiles(f)
  const run = () => api('compareCaptures', checker)({ nativeDir, browserImages: imported.images, log: () => {} })
  const file = path.join(nativeDir, checker.SHOTS[0].nativeFile)
  fs.unlinkSync(file); assert.ok(run().fail > 0)
  write(file, 'corrupt'); assert.ok(run().fail > 0)
  write(file, image(959, 560)); assert.ok(run().fail > 0)
})

// Only the native process boundary is replaced. The real checker, source/artifact
// validation, filesystem, decoder and all twelve predicates run unchanged.
function runner(f) {
  const localRequire = createRequire(CHECKER), module = { exports: {} }, calls = []
  const env = { ...process.env, CARGO_TARGET_DIR: path.join(f.root, 'target') }; delete env.CRABPAD_WEBREF_BROWSER_RESULTS
  let nativeStatus = 0
  let emitFrames = true
  let nativeOutput = 'shot-ui: scenes=[mbox,banner,fileicon,about,naiveselect,scaffold] failed=[] ALL PASS'
  vm.runInNewContext(fs.readFileSync(CHECKER, 'utf8'), {
    module, exports: module.exports, __dirname: path.join(f.root, 'packages', 'crabpad-sdk', 'crabpad', 'reference'), Buffer, URL, console,
    process: { env, execPath: process.execPath, argv: [] },
    require: (name) => ['child_process', 'node:child_process'].includes(name) ? {
      execFileSync() { assert.fail('import --skip-build must not launch a builder or browser') },
      spawnSync(program, args) {
        assert.equal(program, path.join(f.root, 'target/release/crabpad.exe'), 'import must NEVER spawn a browser')
        assert.equal(args[0], '--shot-ui')
        assert.equal(args.length, 2)
        const dir = path.dirname(args[1])
        calls.push({ program, args: [...args] })
        if (emitFrames) for (const shot of checker.SHOTS) write(path.join(dir, shot.nativeFile), pixels()[`${shot.scene}#${shot.frame}`])
        return { status: nativeStatus, stdout: nativeOutput, stderr: '' }
      },
    } : localRequire(name),
  }, { filename: CHECKER })
  write(path.join(f.root, 'target/release/crabpad.exe'), 'synthetic process-boundary marker; never executed')
  return {
    env, calls, setNativeStatus(value) { nativeStatus = value },
    setNativeOutput(value) { nativeOutput = value },
    setNativeFrames(value) { emitFrames = value },
    run(argv) {
      const logs = [], code = api('main', module.exports)(argv, { log: (line) => logs.push(line) })
      return { code, logs: logs.join('\n') }
    },
  }
}

test('CLI import skips Edge, preserves the native run/verdict and attributes provenance plus unsupported capabilities', () => {
  const f = capture(), r = runner(f)
  const result = r.run(['--skip-build', '--browser-results', f.file])
  assert.equal(result.code, 0, result.logs); assert.equal(r.calls.length, 1)
  assert.match(result.logs, /verdict: PASS（native-ui 展示与 web 端一致）/)
  assert.match(result.logs, /不变量 12 条 \/ 通过 12 \/ 失败 0/)
  for (const value of [f.index.manifestHash, f.index.sourceHash, f.index.browserSourceHash, f.index.browserBuildHash, sha(fs.readFileSync(f.file))]) assert.ok(result.logs.includes(value), `missing attribution ${value}`)
  assert.match(result.logs, /official-browser-use/)
  assert.match(result.logs, /DPR.?1\.5.*2.*(未|not)/i)
  assert.match(result.logs, /自动.*(未|not)|automatic.*not/i)
  assert.match(result.logs, /干净.*(未|not)|clean.machine.*not/i)
  r.setNativeStatus(1)
  const failed = r.run(['--skip-build', '--browser-results', f.file])
  assert.equal(failed.code, 1); assert.match(failed.logs, /FAIL native/); assert.doesNotMatch(failed.logs, /verdict: PASS/)
})

test('native capture invocation cannot reuse prior PNGs when the process exits zero without writing frames', () => {
  const f = capture(), r = runner(f)
  nativeFiles(f)
  assert.equal(r.run(['--browser-results', f.file]).code, 0)
  const first = r.calls[0].args[1]
  r.setNativeFrames(false)
  const result = r.run(['--browser-results', f.file])
  assert.equal(result.code, 1, 'old green PNGs must not replace missing output from this invocation')
  assert.notEqual(r.calls[1].args[1], first, 'each capture needs a new empty output directory')
  assert.match(result.logs, /FAIL/)
  assert.doesNotMatch(result.logs, /verdict: PASS/)
})

test('native capture requires one complete green verdict even when all six PNGs exist and exit is zero', () => {
  const f = capture(), r = runner(f)
  for (const output of [
    '', 'SYNTHETIC process exited, but no verdict',
    'shot-ui: scenes=[mbox,banner,fileicon,about,naiveselect,scaffold] failed=[scaffold] FAIL',
    'shot-ui: scenes=[mbox,banner,fileicon,about,naiveselect] failed=[] ALL PASS',
    'shot-ui: scenes=[mbox,banner,fileicon,about,naiveselect,scaffold] failed=[] ALL PASS\nshot-scaffold: FAIL synthetic uncovered behavior',
  ]) {
    r.setNativeOutput(output)
    const result = r.run(['--browser-results', f.file])
    assert.equal(result.code, 1, `native output must not pass: ${JSON.stringify(output)}`)
    assert.match(result.logs, /FAIL native/)
    assert.doesNotMatch(result.logs, /verdict: PASS/)
  }
})

test('environment import works, explicit CLI wins and malformed/missing imports never fall back to a browser or run native', () => {
  const f = capture(), r = runner(f)
  r.env.CRABPAD_WEBREF_BROWSER_RESULTS = f.file
  assert.equal(r.run(['--skip-build']).code, 0)
  r.env.CRABPAD_WEBREF_BROWSER_RESULTS = path.join(f.captureRoot, 'missing-env.json')
  assert.equal(r.run(['--skip-build', '--browser-results', f.file]).code, 0)
  const before = r.calls.length
  for (const argv of [
    ['--skip-build'], ['--browser-results'], ['--browser-results', '--skip-build'],
    ['--skip-build', '--browser-results', path.join(f.captureRoot, 'missing.json')],
    ['--skip-build', '--browser-results', f.file, '--browser-results', f.file],
  ]) {
    const result = r.run(argv)
    assert.equal(result.code, 1, JSON.stringify(argv)); assert.match(result.logs, /FAIL/)
    assert.doesNotMatch(result.logs, /verdict: PASS|缺 msedge/)
  }
  assert.equal(r.calls.length, before)
  mutateIndex(f, (v) => { v.results.pop() })
  assert.equal(r.run(['--skip-build', '--browser-results', f.file]).code, 1)
  assert.equal(r.calls.length, before, 'partial imports are rejected before native execution')
})

test('real Node CLI exits nonzero with an attributable import failure without launching any browser/native process', () => {
  api('main', checker)
  const missing = path.join(RUN, 'real-cli-missing.json')
  const result = spawnSync(process.execPath, [CHECKER, '--skip-build', '--browser-results', missing], {
    cwd: ROOT, env: { ...process.env, CARGO_TARGET_DIR: path.join(RUN, 'target'), CRABPAD_WEBREF_BROWSER_RESULTS: '' }, encoding: 'utf8', timeout: 10000,
  })
  write(path.join(RUN, 'real-cli-missing.stdout.txt'), result.stdout || '')
  write(path.join(RUN, 'real-cli-missing.stderr.txt'), result.stderr || '')
  assert.equal(result.status, 1, result.stderr)
  assert.match(result.stdout, /Browser results.*(read|missing|ENOENT)/i)
  assert.match(result.stdout, /verdict: FAIL/)
  assert.doesNotMatch(result.stdout, /缺 msedge|-- native|verdict: PASS/)
})

test('evidence is explicitly synthetic and remains isolated under target', (t) => {
  t.diagnostic(`SYNTHETIC importer/predicate fixtures only; no browser, Rust build or clean-machine certification. artifacts=${RUN}`)
  assert.equal(path.dirname(RUN), fs.realpathSync(testTempRoot(ROOT)))
})
