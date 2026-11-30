// Selector behavior only: current modules and helpers, actual filenames and node:path.
// Virtual filesystem/process/compiler/time boundaries never launch a native writer,
// Cargo, or a browser. Synthetic empty rectangles/pixels MUST retain comparator FAIL.
const test = require('node:test')
const assert = require('node:assert/strict')
const fs = require('node:fs')
const path = require('node:path')
const vm = require('node:vm')
const { createRequire, wrap } = require('node:module')
const { createHash } = require('node:crypto')
const zlib = require('node:zlib')
const { runBrowserBuilderBoundary } = require('./webref-prepare-target.test.cjs')

const ROOT = path.resolve(__dirname, '../../../..')
const OLD_TARGET = path.join(ROOT, 'target')
const SOURCES = ['check-webref', 'check-layout', 'build-layoutref', 'build-webref']
const SCENES = ['mbox', 'banner', 'about', 'fileicon', 'select']
const sha = bytes => createHash('sha256').update(bytes).digest('hex')
const scenarios = [
  { name: 'default', env: undefined },
  { name: 'absolute', env: path.join(OLD_TARGET, 'selector-absolute') },
  { name: 'relative', env: 'target/selector-relative' },
  { name: 'foreign-cwd', env: 'target/selector-foreign', cwd: path.dirname(ROOT) },
]

async function inDirectory(directory, callback) {
  const original = process.cwd()
  try { process.chdir(directory || ROOT); return await callback() }
  finally { process.chdir(original) }
}

function boundaryHarness(scenario, { oldSelector = false } = {}) {
  const target = path.resolve(ROOT, scenario.env || 'target')
  const files = new Map(), directories = new Set(), links = new Set(), events = []
  const key = file => path.resolve(file)
  function directory(file) {
    file = key(file)
    directories.add(file)
    if (path.dirname(file) !== file) directory(path.dirname(file))
  }
  function put(file, bytes) {
    file = key(file)
    directory(path.dirname(file))
    files.set(file, Buffer.from(bytes))
  }
  function missing(file) {
    const error = new Error('ENOENT: virtual boundary file missing: ' + key(file))
    error.code = 'ENOENT'
    throw error
  }
  function stat(file, options = {}) {
    file = key(file)
    events.push({ kind: 'stat', file })
    if (!files.has(file) && !directories.has(file)) {
      if (options.throwIfNoEntry === false) return undefined
      return missing(file)
    }
    return { size: files.get(file)?.length || 0, nlink: 1,
      isFile: () => files.has(file), isDirectory: () => directories.has(file),
      isSymbolicLink: () => links.has(file) }
  }
  const temporaryCounts = new Map()
  const virtualFs = {
    readFileSync(file, options) {
      file = key(file)
      events.push({ kind: 'read', file })
      if (!files.has(file)) return missing(file)
      const bytes = Buffer.from(files.get(file))
      const encoding = typeof options === 'string' ? options : options?.encoding
      return encoding ? bytes.toString(encoding) : bytes
    },
    writeFileSync(file, bytes, options = {}) {
      file = key(file)
      if (options.flag === 'wx' && files.has(file)) {
        const error = new Error('EEXIST: virtual boundary file exists: ' + file)
        error.code = 'EEXIST'
        throw error
      }
      assert.ok(directories.has(path.dirname(file)), 'virtual write parent must exist')
      events.push({ kind: 'write', file, bytes: Buffer.byteLength(bytes) })
      put(file, bytes)
    },
    existsSync(file) { file = key(file); events.push({ kind: 'exists', file }); return files.has(file) || directories.has(file) },
    statSync: stat, lstatSync: stat,
    mkdirSync(file) { events.push({ kind: 'mkdir', file: key(file) }); directory(file) },
    mkdtempSync(prefix) {
      const count = (temporaryCounts.get(prefix) || 0) + 1
      temporaryCounts.set(prefix, count)
      const file = key(prefix + (count === 1 ? 'virtual-only' : 'virtual-' + count))
      events.push({ kind: 'mkdtemp', file }); directory(file); return file
    },
    readdirSync(file) {
      file = key(file)
      if (!directories.has(file)) return missing(file)
      return [...new Set([...files.keys(), ...directories].filter(p => p !== file && path.dirname(p) === file).map(p => path.basename(p)))].sort()
    },
    renameSync(from, to) {
      from = key(from); to = key(to)
      if (!files.has(from)) return missing(from)
      events.push({ kind: 'rename', from, file: to })
      put(to, files.get(from)); files.delete(from)
    },
  }
  const sourceFiles = [
    ...SOURCES.map(name => 'packages/crabpad-sdk/crabpad/reference/' + name + '.cjs'),
    'packages/crabpad-sdk/build/ui-build-plugins.cjs', 'packages/crabpad-sdk/crabpad/lib/webref-browser-results.cjs',
    'packages/crabpad-sdk/crabpad/lib/layout-parity.cjs', 'packages/crabpad-sdk/crabpad/check/verify.cjs', 'packages/crabpad-sdk/crabpad/reference/webref/layout-cases.cjs',
    'packages/crabpad-sdk/crabpad/reference/webref/entries/layout.js', 'ui/src/scaffold/LayoutFixture.vue',
    'ui/src/styles.css', 'ui/tsconfig.json',
  ]
  for (const file of sourceFiles) put(path.join(ROOT, file), fs.readFileSync(path.join(ROOT, file)))
  const runtimeInput = 'ui/node_modules/@vue/runtime-dom/dist/runtime-dom.esm-bundler.js'
  put(path.join(ROOT, runtimeInput), '// virtual compiler input; not a compiled browser runtime')
  put(path.join(ROOT, 'backend/crates/crabpad-runtime/src/vline/native-styles.tbl'), 'author-styles-boundary')
  for (const chosen of new Set([OLD_TARGET, target])) {
    directory(chosen)
    put(path.join(chosen, 'release/crabpad.exe'), 'native-boundary:' + chosen)
    put(path.join(chosen, 'bundles/ui-bundle.cjs'), 'bundle-boundary:' + chosen)
  }
  const compiler = { async build(options) {
    events.push({ kind: 'compile', file: key(options.outfile), cwd: options.absWorkingDir })
    directory(path.dirname(options.outfile))
    virtualFs.writeFileSync(options.outfile, '// virtual esbuild output, never executable')
    virtualFs.writeFileSync(options.outfile.replace(/[.]js$/, '.css'), '/* virtual esbuild CSS */')
    return { metafile: { inputs: { [runtimeInput]: {} } } }
  } }
  const native = { spawnSync(file, args, options) {
    events.push({ kind: 'spawn', file: key(file), args: [...args], options })
    if (args[0] === '--shot-ui') return { status: 0, stdout: UI_GREEN, stderr: '' }
    assert.equal(args[0], '--layout-json', 'no unexpected external process')
    const option = name => args[args.indexOf(name) + 1]
    virtualFs.writeFileSync(option('--layout-json'), JSON.stringify({
      schemaVersion: 1, runId: option('--layout-run'), sourceHash: option('--layout-source'),
      caseId: option('--layout-case'), dpi: Number(option('--dpi')),
      viewport: { width: Number(option('--layout-width')), height: Number(option('--layout-height')) },
      authorStylesHash: sha(files.get(path.join(ROOT, 'backend/crates/crabpad-runtime/src/vline/native-styles.tbl'))),
      nativeBundleHash: sha(files.get(path.join(options.env.CRABPAD_BUNDLE_DIR, 'ui-bundle.cjs'))),
      rects: [],
    }))
    return { status: 0, stdout: 'layout-json: PASS synthetic-boundary-only', stderr: '' }
  }, execFileSync(file, args, options) {
    events.push({ kind: 'exec', file, args: [...args], options })
    assert.equal(args[0], path.join(ROOT, 'packages/crabpad-sdk/crabpad/reference/build-webref.cjs'))
    const child = runBrowserBuilderBoundary({ file, args, options, env: scenario.env === undefined ? {} : { CARGO_TARGET_DIR: scenario.env },
      files, directories, links, oldChild: oldSelector })
    events.push(...child.events)
    return child.stdout
  } }
  const logs = [], cache = new Map()
  let finishLegacy
  const legacyDone = new Promise(resolve => { finishLegacy = resolve })
  const fixedTime = Date.parse('2026-11-16T12:00:00Z')
  class Clock extends Date { constructor(...args) { super(...(args.length ? args : [fixedTime])) } static now() { return fixedTime } }
  const context = vm.createContext({ Buffer, URL, Date: Clock,
    console: { log: (...values) => { const line = values.join(' '); logs.push(line); if (/^webref 5 场景就绪/.test(line)) finishLegacy(0) }, error: (...values) => logs.push(values.join(' ')) },
    process: { env: scenario.env === undefined ? {} : { CARGO_TARGET_DIR: scenario.env }, argv: [], execPath: process.execPath,
      cwd: () => process.cwd(), exit: code => finishLegacy(code) },
  })
  function load(file) {
    file = key(file)
    if (cache.has(file)) return cache.get(file).exports
    const local = createRequire(file), module = { exports: {} }
    cache.set(file, module)
    const requireBoundary = request => {
      if (['path', 'node:path'].includes(request)) return path
      if (['fs', 'node:fs'].includes(request)) return virtualFs
      if (['child_process', 'node:child_process'].includes(request)) return native
      if (key(request) === path.join(ROOT, 'ui/node_modules/esbuild')) return compiler
      const resolved = local.resolve(request)
      if (resolved.startsWith(path.join(ROOT, 'packages/crabpad-sdk/crabpad') + path.sep) && resolved.endsWith('.cjs')) return load(resolved)
      return local(request)
    }
    let source = fs.readFileSync(file, 'utf8')
    if (oldSelector && SOURCES.some(name => file === path.join(ROOT, 'packages/crabpad-sdk/crabpad/reference', name + '.cjs'))) {
      // Counterfactual touches only this VM string; no production file is modified.
      source = source.replace("const TARGET = path.resolve(ROOT, process.env.CARGO_TARGET_DIR || 'target')", "const TARGET = path.join(ROOT, 'target')")
    }
    if (oldSelector && file === path.join(ROOT, 'packages/crabpad-sdk/crabpad/lib/webref-browser-results.cjs')) {
      // Keep old direct-consumer counterfactual fixtures internally coherent; the
      // new prepare suite separately rejects old-helper/new-child disagreement.
      source = source.replace("const childWebrefDir = path.join(path.resolve(root, process.env.CARGO_TARGET_DIR || 'target'), 'webref')", "const childWebrefDir = path.join(root, 'target/webref')")
    }
    const evaluate = vm.runInContext(wrap(source), context, { filename: file })
    evaluate(module.exports, requireBoundary, module, file, path.dirname(file))
    return module.exports
  }
  return { target, files, links, events, logs, put, directory, load, legacyDone,
    clear() { events.length = 0; logs.length = 0 },
    json(file) { return JSON.parse(files.get(key(file)).toString('utf8')) },
    log: value => logs.push(String(value)),
  }
}

const UI_GREEN = [
  'shot-mbox: PASS(MessageBox)', 'shot-banner: PASS(RecoveryBanner)',
  'shot-fileicon: PASS(FileIcon)', 'shot-about: PASS(AboutDialog)',
  'shot-naiveselect: PASS(naive)', 'shot-scaffold: checks=12 failed=0 PASS(scaffold)',
  'shot-ui: scenes=[mbox,banner,fileicon,about,naiveselect,scaffold] failed=[] ALL PASS',
].join('\n')

function png() {
  function crc(bytes) {
    let n = 0xffffffff
    for (const byte of bytes) { n ^= byte; for (let i = 0; i < 8; i++) n = (n >>> 1) ^ ((n & 1) ? 0xedb88320 : 0) }
    return (n ^ 0xffffffff) >>> 0
  }
  function chunk(tag, bytes) {
    const type = Buffer.from(tag), result = Buffer.alloc(bytes.length + 12)
    result.writeUInt32BE(bytes.length); type.copy(result, 4); bytes.copy(result, 8)
    result.writeUInt32BE(crc(Buffer.concat([type, bytes])), result.length - 4)
    return result
  }
  const header = Buffer.alloc(13); header.writeUInt32BE(960); header.writeUInt32BE(560, 4); header[8] = 8; header[9] = 2
  return Buffer.concat([Buffer.from('89504e470d0a1a0a', 'hex'), chunk('IHDR', header), chunk('IDAT', zlib.deflateSync(Buffer.alloc((960 * 3 + 1) * 560))), chunk('IEND', Buffer.alloc(0))])
}
const EMPTY_PNG = png()

function webrefFixture(h) {
  const captureRoot = path.join(OLD_TARGET, 'selector-capture')
  const helper = h.load(path.join(ROOT, 'packages/crabpad-sdk/crabpad/lib/webref-browser-results.cjs'))
  const manifest = helper.prepareBrowserCapture({ root: ROOT, captureRoot, runId: 'selector-only' })
  const index = h.json(path.join(captureRoot, 'browser-results.template.json'))
  index.provenance = { collector: 'official-browser-use', browser: 'synthetic-boundary-not-browser', capturedAt: '2026-11-16T12:00:00Z' }
  for (const result of index.results) {
    const frame = manifest.frames.find(frame => frame.scene === result.scene && frame.frame === result.frame)
    Object.assign(result, { viewport: { width: 960, height: 560 }, dpi: 1, pageUrl: frame.url,
      title: 'webref ' + result.scene + '#' + result.frame, capturedAt: index.provenance.capturedAt, errors: [], imageHash: sha(EMPTY_PNG) })
    h.put(path.join(captureRoot, result.image), EMPTY_PNG)
  }
  const file = path.join(captureRoot, 'browser-results.json')
  h.put(file, JSON.stringify(index)); h.clear()
  return file
}

async function layoutFixture(h) {
  const reference = await h.load(path.join(ROOT, 'packages/crabpad-sdk/crabpad/reference/build-layoutref.cjs')).main({ outDir: path.join(h.target, 'selector-fixture') })
  const file = path.join(OLD_TARGET, 'selector-layout-results.json')
  h.put(file, JSON.stringify({ schemaVersion: 1, runId: 'selector-only', sourceHash: reference.seal.sourceHash,
    browserSourceHash: reference.seal.browserSourceHash, browserJsHash: reference.seal.jsHash, browserCssHash: reference.seal.cssHash,
    results: [],
  }))
  h.clear()
  return file
}

async function observe(name, scenario, options = {}) {
  const h = boundaryHarness(scenario, options)
  let code, file
  if (name === 'check-webref') {
    file = webrefFixture(h)
    code = h.load(path.join(ROOT, 'packages/crabpad-sdk/crabpad/reference/check-webref.cjs')).main(['--browser-results', file], { log: h.log })
    assert.equal(code, 1, 'synthetic capture lacks native PNGs and must retain FAIL')
    assert.ok(h.logs.some(line => /^FAIL mbox#1/.test(line)), h.logs.join('\n'))
  } else if (name === 'check-layout') {
    file = await layoutFixture(h)
    code = await h.load(path.join(ROOT, 'packages/crabpad-sdk/crabpad/reference/check-layout.cjs')).main(['--browser-results', file], { log: h.log })
    assert.equal(code, 1, 'missing browser rectangles must retain comparator FAIL')
    assert.ok(h.events.some(event => event.kind === 'spawn'), h.logs.join('\n'))
  } else if (name === 'build-layoutref') {
    await h.load(path.join(ROOT, 'packages/crabpad-sdk/crabpad/reference/build-layoutref.cjs')).main()
  } else {
    h.load(path.join(ROOT, 'packages/crabpad-sdk/crabpad/reference/build-webref.cjs'))
    assert.equal(await h.legacyDone, 0, h.logs.join('\n'))
  }
  return h
}

function paths(name, h) {
  const reads = h.events.filter(event => event.kind === 'read').map(event => event.file)
  const writes = h.events.filter(event => event.kind === 'write').map(event => event.file)
  const spawns = h.events.filter(event => event.kind === 'spawn')
  const compiles = h.events.filter(event => event.kind === 'compile')
  if (name === 'check-webref') {
    assert.equal(spawns[0].file, path.join(h.target, 'release/crabpad.exe'), 'webref observed native executable path')
    const nativeDir = path.join(h.target, 'webref/native-virtual-only')
    assert.equal(spawns[0].args[1], path.join(nativeDir, 'ui'), 'webref observed native output argument')
    assert.ok(writes.includes(path.join(nativeDir, 'stdout.txt')), 'native stdout stays in selected webref output')
    for (const scene of SCENES) assert.ok(reads.includes(path.join(h.target, 'webref', scene, 'index.js')), 'importer reads selected build artifact for ' + scene)
    assert.equal(compiles.length, 0, 'import does not compile or recapture')
  } else if (name === 'check-layout') {
    assert.equal(spawns[0].file, path.join(h.target, 'release/crabpad.exe'), 'layout observed native executable path')
    const out = path.join(h.target, 'verify/layout/run-virtual-only')
    assert.ok(writes.includes(path.join(out, 'run.claim')), 'layout default output is selected target')
    assert.equal(compiles[0].file, path.join(out, 'browser/index.js'), 'real reference builder receives selected output')
    assert.ok(reads.includes(path.join(h.target, 'bundles/ui-bundle.cjs')), 'nativeBundleHash reads selected bundle')
    assert.ok(reads.includes(path.join(ROOT, 'backend/crates/crabpad-runtime/src/vline/native-styles.tbl')), 'author styles remain source-root relative')
    const summary = h.json(path.join(out, 'verdict.json'))
    assert.equal(summary.nativeBundleHash, sha(h.files.get(path.join(h.target, 'bundles/ui-bundle.cjs'))))
    assert.equal(summary.nativeExeHash, sha(h.files.get(path.join(h.target, 'release/crabpad.exe'))))
    assert.equal(summary.ok, false, 'path tests never certify synthetic empty envelopes')
    const manifest = h.load(path.join(ROOT, 'packages/crabpad-sdk/crabpad/reference/webref/layout-cases.cjs'))
    assert.equal(spawns.length, manifest.cases.length * manifest.dpis.length, 'current manifest is traversed without replacing its cases or comparator')
    for (const call of spawns) {
      assert.equal(call.options.cwd, ROOT)
      assert.equal(call.options.env.TEMP, path.join(h.target, 'tmp'))
      assert.equal(call.options.env.TMP, path.join(h.target, 'tmp'))
      assert.equal(call.options.env.CRABPAD_BUNDLE_DIR, path.join(h.target, 'bundles'))
      assert.ok(call.args[1].startsWith(out + path.sep), 'all native JSON output arguments use selected evidence root')
    }
  } else if (name === 'build-layoutref') {
    assert.equal(compiles[0].file, path.join(h.target, 'layoutref/index.js'), 'layoutref observed compiler output')
    assert.equal(compiles[0].cwd, ROOT)
    assert.ok(writes.includes(path.join(h.target, 'layoutref/sources.json')), 'real source seal is written under selected target')
  } else {
    assert.equal(compiles[0].file, path.join(h.target, 'webref/mbox/index.js'), 'legacy webref observed compiler output')
    assert.equal(compiles.length, SCENES.length)
    for (const scene of SCENES) assert.ok(writes.includes(path.join(h.target, 'webref', scene, 'index.html')), 'legacy HTML output follows selected target for ' + scene)
  }
}

for (const name of SOURCES) for (const scenario of scenarios) {
  test(name + ' consumes selected paths: ' + scenario.name, async t => inDirectory(scenario.cwd, async () => {
    const h = await observe(name, scenario)
    t.diagnostic(JSON.stringify({ module: name, scenario: scenario.name, cwd: process.cwd(), target: h.target,
      observed: ['read', 'write', 'spawn', 'compile', 'mkdtemp'].flatMap(kind => h.events
        .filter(event => event.kind === kind && event.file.startsWith(h.target + path.sep)).slice(0, 3)
        .map(event => ({ kind: event.kind, file: event.file }))),
      boundary: 'synthetic filesystem/process/compiler/time; NOT native/browser/Desktop/layout acceptance' }))
    paths(name, h)
  }))
}

for (const name of SOURCES) test('old-selector counterfactual is rejected: ' + name, async t => inDirectory(ROOT, async () => {
  const h = await observe(name, scenarios[1], { oldSelector: true })
  assert.throws(() => paths(name, h), error => {
    assert.equal(error.code, 'ERR_ASSERTION', 'counterfactual must fail an expected-path assertion, not imports/types')
    assert.equal(error.actual, path.join(OLD_TARGET, name === 'build-layoutref' ? 'layoutref/index.js' : name === 'build-webref' ? 'webref/mbox/index.js' : 'release/crabpad.exe'))
    assert.equal(error.expected, path.join(h.target, name === 'build-layoutref' ? 'layoutref/index.js' : name === 'build-webref' ? 'webref/mbox/index.js' : 'release/crabpad.exe'))
    t.diagnostic(JSON.stringify({ counterfactual: name, rejection: error.code, actual: error.actual, expected: error.expected, sourceWrites: 0 }))
    return true
  })
}))

test('empty target environment retains default layoutref output', async () => inDirectory(ROOT, async () => {
  const h = await observe('build-layoutref', { env: '' })
  paths('build-layoutref', h)
}))

test('layout default reruns preserve previous evidence and execute the full matrix in a fresh directory', async t => inDirectory(ROOT, async () => {
  const h = boundaryHarness(scenarios[0]), browser = await layoutFixture(h)
  const main = h.load(path.join(ROOT, 'packages/crabpad-sdk/crabpad/reference/check-layout.cjs')).main
  assert.equal(await main(['--browser-results', browser], { log: h.log }), 1)
  const claim = h.events.find(event => event.kind === 'write' && path.basename(event.file) === 'run.claim')
  assert.ok(claim)
  const firstOutput = path.dirname(claim.file)
  const firstFiles = new Map([...h.files].filter(([file]) => file.startsWith(firstOutput + path.sep)).map(([file, bytes]) => [file, Buffer.from(bytes)]))
  const manifest = h.load(path.join(ROOT, 'packages/crabpad-sdk/crabpad/reference/webref/layout-cases.cjs'))
  h.clear()
  assert.equal(await main(['--browser-results', browser], { log: h.log }), 1, 'missing synthetic browser rectangles must remain FAIL')
  assert.equal(h.events.filter(event => event.kind === 'spawn').length, manifest.cases.length * manifest.dpis.length, 'a rerun must execute every case/DPI instead of refusing the previous output')
  const secondClaim = h.events.find(event => event.kind === 'write' && path.basename(event.file) === 'run.claim')
  assert.ok(secondClaim)
  assert.notEqual(path.dirname(secondClaim.file), firstOutput)
  for (const [file, bytes] of firstFiles) assert.deepEqual(h.files.get(file), bytes, 'previous evidence is immutable: ' + file)
  assert.equal(h.logs.some(line => /verdict: PASS/.test(line)), false)
  t.diagnostic(JSON.stringify({ firstOutput, secondOutput: path.dirname(secondClaim.file), pairs: manifest.cases.length * manifest.dpis.length, sourceWrites: 0, boundary: 'virtual filesystem/compiler/process; empty browser input remains FAIL, not layout acceptance' }))
}))

test('explicit layout evidence is refused on reuse before any build or native process', async () => inDirectory(ROOT, async () => {
  const h = boundaryHarness(scenarios[1]), browser = await layoutFixture(h)
  const out = path.join(h.target, 'explicit-rerun-evidence')
  const main = h.load(path.join(ROOT, 'packages/crabpad-sdk/crabpad/reference/check-layout.cjs')).main
  assert.equal(await main(['--browser-results', browser, '--out', out], { log: h.log }), 1)
  const before = new Map([...h.files].filter(([file]) => file.startsWith(out + path.sep)).map(([file, bytes]) => [file, Buffer.from(bytes)]))
  h.clear()
  assert.equal(await main(['--browser-results', browser, '--out', out], { log: h.log }), 1)
  assert.ok(h.logs.some(line => line.includes('Evidence directory is not empty')))
  assert.equal(h.events.filter(event => ['write', 'compile', 'spawn', 'mkdtemp'].includes(event.kind)).length, 0)
  for (const [file, bytes] of before) assert.deepEqual(h.files.get(file), bytes)
}))

test('explicit layout exe/output are preserved and out-of-target evidence is rejected before build', async () => inDirectory(ROOT, async () => {
  const h = boundaryHarness(scenarios[1]), browser = await layoutFixture(h)
  const exe = path.join(OLD_TARGET, 'explicit-native.exe'), out = path.join(h.target, 'explicit-evidence')
  h.put(exe, 'explicit native boundary')
  const main = h.load(path.join(ROOT, 'packages/crabpad-sdk/crabpad/reference/check-layout.cjs')).main
  assert.equal(await main(['--exe', exe, '--out', out, '--browser-results', browser], { log: h.log }), 1)
  assert.equal(h.events.find(event => event.kind === 'spawn').file, exe)
  assert.ok(h.files.has(path.join(out, 'verdict.json')))
  h.clear()
  assert.equal(await main(['--exe', exe, '--out', path.join(OLD_TARGET, 'outside-selected'), '--browser-results', browser], { log: h.log }), 1)
  assert.ok(h.logs.some(line => line.includes('Layout evidence must be below target')))
  assert.equal(h.events.filter(event => ['write', 'compile', 'spawn'].includes(event.kind)).length, 0)
}))

test('layoutref explicit output honors selected restriction and never falls back to old root', async () => inDirectory(ROOT, async () => {
  const h = boundaryHarness(scenarios[1]), main = h.load(path.join(ROOT, 'packages/crabpad-sdk/crabpad/reference/build-layoutref.cjs')).main
  const out = path.join(h.target, 'explicit-reference')
  await main({ outDir: out })
  assert.equal(h.events.find(event => event.kind === 'compile').file, path.join(out, 'index.js'))
  for (const invalid of [h.target, path.join(OLD_TARGET, 'outside-selected'), path.dirname(OLD_TARGET)]) {
    h.clear()
    await assert.rejects(main({ outDir: invalid }), /Layout oracle output must be a subdirectory of target/)
    assert.equal(h.events.filter(event => ['write', 'compile'].includes(event.kind)).length, 0)
  }
}))

test('webref missing capture, missing selected artifacts and linked imports retain FAIL without native fallback', async () => inDirectory(ROOT, async () => {
  const h = boundaryHarness(scenarios[1]), file = webrefFixture(h), main = h.load(path.join(ROOT, 'packages/crabpad-sdk/crabpad/reference/check-webref.cjs')).main
  assert.equal(main([], { log: h.log }), 1)
  assert.ok(h.logs.some(line => line.includes('缺少 --browser-results')))
  assert.equal(h.events.filter(event => ['spawn', 'compile', 'write'].includes(event.kind)).length, 0)
  h.clear()
  h.links.add(file)
  assert.equal(main(['--browser-results', file], { log: h.log }), 1)
  assert.ok(h.logs.some(line => line.includes('Linked resource')))
  assert.equal(h.events.filter(event => ['spawn', 'compile', 'write'].includes(event.kind)).length, 0)
  h.links.delete(file); h.clear()
  h.files.delete(path.join(h.target, 'webref/mbox/index.js'))
  assert.equal(main(['--browser-results', file], { log: h.log }), 1)
  assert.ok(h.logs.some(line => line.includes(path.join(h.target, 'webref/mbox/index.js'))), h.logs.join('\n'))
  assert.equal(h.events.filter(event => ['spawn', 'compile', 'write'].includes(event.kind)).length, 0)
  assert.equal(h.events.filter(event => event.kind === 'read' && event.file === path.join(OLD_TARGET, 'webref/mbox/index.js')).length, 0, 'existing old-root artifact is not a fallback')
}))
