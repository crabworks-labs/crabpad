// Official preparation wire only. Current helper/caller/child code is evaluated at
// its actual filename with real node:path. The sync process boundary runs a plain
// Node worker which awaits the UNMODIFIED async child in a VM, with inherited env
// and cwd. Only filesystem/process/compiler/time boundaries are virtual. No real
// esbuild/native/Cargo/browser run, and no real target artifact is read or written.
// Worker compiler bytes are fixtures, not browser capture or geometry acceptance.
const assert = require('node:assert/strict')
const fs = require('node:fs')
const path = require('node:path')
const vm = require('node:vm')
const { createRequire, wrap } = require('node:module')
const { createHash } = require('node:crypto')
const { execFileSync } = require('node:child_process')

const ROOT = path.resolve(__dirname, '../../../..')
const PROJECT_TARGET = path.join(ROOT, 'target')
const HELPER = path.join(ROOT, 'packages/crabpad-sdk/crabpad/lib/webref-browser-results.cjs')
const CALLER = path.join(ROOT, 'packages/crabpad-sdk/crabpad/reference/check-webref.cjs')
const CHILD = path.join(ROOT, 'packages/crabpad-sdk/crabpad/reference/build-webref.cjs')
const SCENES = ['mbox', 'banner', 'about', 'fileicon', 'select']
const RUNTIME_INPUT = 'ui/node_modules/@vue/runtime-dom/dist/runtime-dom.esm-bundler.js'
const HELPER_SELECTOR = "const childWebrefDir = path.join(path.resolve(root, process.env.CARGO_TARGET_DIR || 'target'), 'webref')"
const CHILD_SELECTOR = "const TARGET = path.resolve(ROOT, process.env.CARGO_TARGET_DIR || 'target')"
const sha = bytes => createHash('sha256').update(bytes).digest('hex')

function virtualFilesystem(snapshot = {}, actor = 'prepare') {
  const files = new Map((snapshot.files || []).map(([file, bytes]) => [file, Buffer.from(bytes, 'base64')]))
  const directories = new Set(snapshot.directories || []), links = new Set(snapshot.links || []), events = []
  const key = file => path.resolve(file)
  function directory(file) {
    file = key(file); directories.add(file)
    if (path.dirname(file) !== file) directory(path.dirname(file))
  }
  function put(file, bytes) { file = key(file); directory(path.dirname(file)); files.set(file, Buffer.from(bytes)) }
  function missing(file) {
    const error = new Error('ENOENT: virtual boundary file missing: ' + key(file)); error.code = 'ENOENT'; throw error
  }
  function stat(file, options = {}) {
    file = key(file); events.push({ kind: 'stat', actor, file })
    if (!files.has(file) && !directories.has(file)) {
      if (options.throwIfNoEntry === false) return undefined
      return missing(file)
    }
    return { size: files.get(file)?.length || 0, nlink: 1, isFile: () => files.has(file),
      isDirectory: () => directories.has(file), isSymbolicLink: () => links.has(file) }
  }
  const api = {
    readFileSync(file, options) {
      file = key(file); events.push({ kind: 'read', actor, file })
      if (!files.has(file)) return missing(file)
      const bytes = Buffer.from(files.get(file)), encoding = typeof options === 'string' ? options : options?.encoding
      return encoding ? bytes.toString(encoding) : bytes
    },
    writeFileSync(file, bytes, options = {}) {
      file = key(file)
      if (options.flag === 'wx' && files.has(file)) {
        const error = new Error('EEXIST: virtual boundary file exists: ' + file); error.code = 'EEXIST'; throw error
      }
      assert.ok(directories.has(path.dirname(file)), 'virtual output parent must exist')
      events.push({ kind: 'write', actor, file, bytes: Buffer.byteLength(bytes) }); put(file, bytes)
    },
    existsSync(file) { file = key(file); events.push({ kind: 'exists', actor, file }); return files.has(file) || directories.has(file) },
    statSync: stat, lstatSync: stat,
    mkdirSync(file) { events.push({ kind: 'mkdir', actor, file: key(file) }); directory(file) },
    readdirSync(file) {
      file = key(file); events.push({ kind: 'readdir', actor, file })
      if (!directories.has(file)) return missing(file)
      return [...new Set([...files.keys(), ...directories].filter(p => p !== file && path.dirname(p) === file).map(p => path.basename(p)))].sort()
    },
    renameSync(from, to) {
      from = key(from); to = key(to)
      if (!files.has(from)) return missing(from)
      assert.ok(directories.has(path.dirname(to)), 'virtual rename parent must exist')
      events.push({ kind: 'rename', actor, from, file: to }); put(to, files.get(from)); files.delete(from)
    },
  }
  return { files, directories, links, events, api, directory, put,
    snapshot: () => ({ files: [...files].map(([file, bytes]) => [file, bytes.toString('base64')]), directories: [...directories], links: [...links] }) }
}

function runBrowserBuilderBoundary({ file, args, options, env, files, directories, links, oldChild = false }) {
  // Preserve the helper's original child argv/options and inherited environment in
  // the payload. The actual subprocess is only this Node fixture worker; it does
  // not execute the default builder directly or run a compiler/native/browser.
  const inherited = options.env === undefined ? env : options.env
  const payload = { file: args[0], argv: [file, ...args], env: inherited, oldChild,
    snapshot: { files: [...files].map(([name, bytes]) => [name, bytes.toString('base64')]), directories: [...directories], links: [...links] } }
  const output = execFileSync(file, [__filename, '--prepare-child-worker'], {
    ...options, env: inherited, input: JSON.stringify(payload),
  })
  const result = JSON.parse(output)
  // Completion is mandatory: the real child awaited every scene before this
  // reply. Do not infer success from merely loading an async module.
  assert.equal(result.filename, args[0]); assert.equal(result.cwd, options.cwd)
  assert.deepEqual(result.env, inherited); assert.deepEqual(result.argv, payload.argv)
  assert.equal(result.sourceHash, sha(files.get(args[0])), 'child source matches current sealed fixture bytes')
  files.clear(); for (const [name, bytes] of result.snapshot.files) files.set(name, Buffer.from(bytes, 'base64'))
  directories.clear(); for (const name of result.snapshot.directories) directories.add(name)
  links.clear(); for (const name of result.snapshot.links) links.add(name)
  if (result.exitCode !== 0) {
    const error = new Error('Node fixture child failed: ' + result.stderr)
    error.status = result.exitCode; error.stdout = result.stdout; error.stderr = result.stderr; throw error
  }
  return result
}

async function childWorker(payload) {
  const h = virtualFilesystem(payload.snapshot, 'child'), cache = new Map(), logs = [], errors = []
  let finish
  const done = new Promise(resolve => { finish = resolve })
  const original = fs.readFileSync(payload.file, 'utf8')
  let evaluatedHash = sha(original)
  const compiler = { async build(options) {
    const observed = { ...options, plugins: options.plugins.map(plugin => plugin.name) }
    h.events.push({ kind: 'compile', actor: 'child-compiler', file: path.resolve(options.outfile), options: observed, cwd: process.cwd() })
    h.api.writeFileSync(options.outfile, '// virtual compiler output for ' + options.entryPoints[0] + '\n')
    h.api.writeFileSync(options.outfile.replace(/[.]js$/, '.css'), '/* virtual compiler CSS; not rendering evidence */')
    return { metafile: { inputs: { [RUNTIME_INPUT]: {} } } }
  } }
  const context = vm.createContext({ Buffer, URL, process: { env: payload.env, argv: payload.argv,
    cwd: () => process.cwd(), execPath: payload.argv[0], exit: code => finish(code) },
    console: { log: (...values) => {
      const line = values.join(' '); logs.push(line); h.events.push({ kind: 'child-log', line })
      if (/^webref 5 场景就绪/.test(line)) finish(0)
    }, error: (...values) => errors.push(values.map(value => value?.stack || String(value)).join(' ')) },
  })
  function load(file) {
    file = path.resolve(file)
    if (cache.has(file)) return cache.get(file).exports
    const local = createRequire(file), module = { exports: {} }; cache.set(file, module)
    const requireBoundary = request => {
      if (['path', 'node:path'].includes(request)) return path
      if (['fs', 'node:fs'].includes(request)) return h.api
      if (['child_process', 'node:child_process'].includes(request)) return {
        execFileSync() { throw new Error('Unexpected process call in browser child fixture') },
        spawnSync() { throw new Error('Unexpected process call in browser child fixture') },
      }
      if (request === path.join(ROOT, 'ui/node_modules/esbuild')) return compiler
      const resolved = local.resolve(request)
      if (resolved.startsWith(path.join(ROOT, 'packages/crabpad-sdk/crabpad') + path.sep) && resolved.endsWith('.cjs')) return load(resolved)
      return local(request)
    }
    let source = fs.readFileSync(file, 'utf8')
    if (payload.oldChild && file === payload.file) {
      assert.ok(source.includes(CHILD_SELECTOR), 'counterfactual must change the actual child selector')
      source = source.replace(CHILD_SELECTOR, "const TARGET = path.join(ROOT, 'target')")
      evaluatedHash = sha(source)
    }
    vm.runInContext(wrap(source), context, { filename: file })(module.exports, requireBoundary, module, file, path.dirname(file))
    return module.exports
  }
  let exitCode
  try { load(payload.file); exitCode = await done } catch (error) { errors.push(error.stack); exitCode = 1 }
  return { filename: payload.file, sourceHash: sha(original), evaluatedHash, cwd: process.cwd(), env: payload.env,
    argv: payload.argv, exitCode, stdout: logs.join('\n'), stderr: errors.join('\n'), events: h.events, snapshot: h.snapshot() }
}

function prepareHarness(scenario, { oldHelper = false, oldChild = false } = {}) {
  const h = virtualFilesystem(), env = scenario.env === undefined ? {} : { CARGO_TARGET_DIR: scenario.env }
  const target = path.resolve(ROOT, scenario.env || 'target'), buildDir = path.join(target, 'webref')
  const captureRoot = path.join(PROJECT_TARGET, 'prepare-capture-' + scenario.name)
  for (const file of [HELPER, CALLER, CHILD, path.join(ROOT, 'packages/crabpad-sdk/build/ui-build-plugins.cjs'),
    path.join(ROOT, 'ui/tsconfig.json'), path.join(ROOT, 'ui/src/styles.css'), path.join(ROOT, RUNTIME_INPUT),
    ...SCENES.map(scene => path.join(ROOT, 'packages/crabpad-sdk/crabpad/reference/webref/entries', scene + '.js'))]) h.put(file, fs.readFileSync(file))
  h.directory(ROOT); h.events.length = 0
  const logs = [], delegates = [], cache = new Map(), vmProcess = { env, argv: [], execPath: process.execPath, cwd: () => process.cwd() }
  let mainModule
  const external = {
    execFileSync(file, args, options) {
      h.events.push({ kind: 'exec', file, args: [...args], options, inheritedEnv: env })
      const result = runBrowserBuilderBoundary({ file, args, options, env, files: h.files, directories: h.directories, links: h.links, oldChild })
      delegates.push(result); h.events.push(...result.events); return result.stdout
    },
    spawnSync() { throw new Error('Unexpected native/browser process in preparation fixture') },
  }
  const fixedTime = Date.parse('2026-11-16T12:00:00Z')
  class Clock extends Date { constructor(...args) { super(...(args.length ? args : [fixedTime])) } static now() { return fixedTime } }
  const context = vm.createContext({ Buffer, URL, Date: Clock, process: vmProcess,
    console: { log: (...values) => logs.push(values.join(' ')), error: (...values) => logs.push(values.join(' ')) } })
  function load(file, asMain = false) {
    file = path.resolve(file)
    if (cache.has(file)) return cache.get(file).exports
    const local = createRequire(file), module = { exports: {} }; cache.set(file, module)
    if (asMain) mainModule = module
    const requireBoundary = request => {
      if (['path', 'node:path'].includes(request)) return path
      if (['fs', 'node:fs'].includes(request)) return h.api
      if (['child_process', 'node:child_process'].includes(request)) return external
      const resolved = local.resolve(request)
      if (resolved.startsWith(path.join(ROOT, 'packages/crabpad-sdk/crabpad') + path.sep) && resolved.endsWith('.cjs')) return load(resolved)
      return local(request)
    }
    requireBoundary.main = mainModule
    let source = fs.readFileSync(file, 'utf8')
    if (oldHelper && file === HELPER) source = source.replace(HELPER_SELECTOR, "const childWebrefDir = path.join(root, 'target/webref')")
    vm.runInContext(wrap(source), context, { filename: file })(module.exports, requireBoundary, module, file, path.dirname(file))
    return module.exports
  }
  function prepare(options = {}) {
    try { return { status: 0, manifest: load(HELPER).prepareBrowserCapture({ root: ROOT, captureRoot, runId: 'prepare-' + scenario.name, ...options }) } }
    catch (error) { return { status: 1, error: error.message } }
  }
  function cli(argv = ['--prepare-browser', captureRoot, '--base-url', 'http://127.0.0.1:8765/']) {
    vmProcess.argv = [process.execPath, CALLER, ...argv]; load(CALLER, true)
    return { status: vmProcess.exitCode, manifest: h.files.has(path.join(captureRoot, 'capture-manifest.json')) ? JSON.parse(h.files.get(path.join(captureRoot, 'capture-manifest.json'))) : undefined,
      error: logs.find(line => line.startsWith('FAIL ')) }
  }
  return { ...h, env, target, buildDir, captureRoot, logs, delegates, load, prepare, cli }
}

async function inDirectory(directory, callback) {
  const original = process.cwd()
  try { process.chdir(directory || ROOT); return await callback() }
  finally { process.chdir(original) }
}
function diagnose(t, h, mode, result) {
  t.diagnostic(JSON.stringify({ mode, parentCwd: process.cwd(), env: h.env, selected: h.target, status: result.status, error: result.error,
    delegate: h.delegates.map(child => ({ filename: child.filename, sourceHash: child.sourceHash, evaluatedHash: child.evaluatedHash,
      cwd: child.cwd, env: child.env, argv: child.argv, exitCode: child.exitCode })),
    reads: h.events.filter(e => e.kind === 'read' && e.file.startsWith(PROJECT_TARGET + path.sep)).map(e => e.file),
    writes: h.events.filter(e => e.kind === 'write').map(e => e.file),
    moves: h.events.filter(e => e.kind === 'rename').map(e => [e.from, e.file]),
    compiles: h.events.filter(e => e.kind === 'compile').map(e => e.file) }))
  t.diagnostic('Boundary: plain Node fixture worker; current async child awaited; virtual artifact writes only; NOT native/browser/Desktop/102-pair acceptance.')
}
function assertPrepared(h, result) {
  assert.equal(result.status, 0, 'official preparation must consume the current inherited-target child output: ' + (result.error || ''))
  const exec = h.events.find(event => event.kind === 'exec')
  assert.equal(exec.file, process.execPath); assert.deepEqual(exec.args, [CHILD])
  assert.deepEqual(JSON.parse(JSON.stringify(exec.options)), { cwd: ROOT, encoding: 'utf8', timeout: 120000, maxBuffer: 16 * 1024 * 1024 })
  assert.equal(h.delegates.length, 1); assert.equal(h.delegates[0].exitCode, 0)
  assert.deepEqual(h.delegates[0].env, h.env); assert.equal(h.delegates[0].cwd, ROOT)
  const compiles = h.events.filter(event => event.kind === 'compile')
  assert.deepEqual(compiles.map(event => event.file), SCENES.map(scene => path.join(h.buildDir, scene, 'index.js')))
  for (const event of compiles) {
    assert.deepEqual(event.options.alias, {}); assert.equal(event.options.platform, 'browser')
    assert.equal(event.options.format, 'iife'); assert.equal(event.options.target, 'es2020')
    assert.equal(event.options.minify, true); assert.equal(event.options.metafile, true)
    assert.deepEqual(event.options.entryPoints, [path.join(ROOT, 'packages/crabpad-sdk/crabpad/reference/webref/entries', path.basename(path.dirname(event.file)) + '.js')])
    assert.deepEqual(event.options.nodePaths, [path.join(ROOT, 'ui/node_modules')])
    assert.deepEqual(event.options.tsconfigRaw, JSON.parse(fs.readFileSync(path.join(ROOT, 'ui/tsconfig.json'), 'utf8')))
  }
  assert.equal(result.manifest.captureRoot, h.captureRoot); assert.equal(result.manifest.buildFiles.length, 15)
  for (const row of result.manifest.buildFiles) {
    const actual = h.files.get(path.join(h.buildDir, row.path))
    assert.equal(row.sha256, sha(actual)); assert.equal(row.size, actual.length)
    assert.ok(h.events.some(event => event.kind === 'read' && event.file === path.join(h.buildDir, row.path)))
  }
  for (const scene of SCENES) {
    assert.equal(h.files.get(path.join(h.captureRoot, 'pages', scene, 'index.js')).toString(), h.files.get(path.join(h.buildDir, scene, 'index.js')).toString())
  }
  assert.equal(h.files.has(path.join(h.captureRoot, 'browser-results.json')), false, 'preparation is not collection')
  assert.equal([...h.files.keys()].some(file => /[.]png$/.test(file)), false, 'no capture images synthesized by preparation')
  if (h.target !== PROJECT_TARGET) assert.equal([...h.files.keys()].some(file => file.startsWith(path.join(PROJECT_TARGET, 'webref') + path.sep)), false, 'no old-root artifacts planted or used')
}

function registerTests() {
  const test = require('node:test')
  const scenarios = [{ name: 'default', env: undefined }, { name: 'absolute', env: path.join(PROJECT_TARGET, 'prepare-absolute') },
    { name: 'relative', env: 'target/prepare-relative' }, { name: 'foreign-cwd', env: 'target/prepare-foreign', cwd: path.dirname(ROOT) }]
  for (const scenario of scenarios) for (const mode of ['helper', 'cli']) {
    test('prepare current inherited child: ' + mode + ' ' + scenario.name, async t => inDirectory(scenario.cwd, () => {
      const h = prepareHarness(scenario), result = mode === 'helper' ? h.prepare() : h.cli()
      diagnose(t, h, mode, result); assertPrepared(h, result)
      if (mode === 'cli') assert.ok(h.logs.some(line => line.startsWith('NOT_RUN:')))
    }))
  }
  test('matching explicit build directory remains supported', async t => inDirectory(ROOT, () => {
    const h = prepareHarness(scenarios[1]), result = h.prepare({ webrefDir: path.join(h.buildDir, '..', 'webref') })
    diagnose(t, h, 'explicit-match', result); assertPrepared(h, result)
  }))
  test('mismatched explicit build directory rejects before prior moves or writes', async t => inDirectory(ROOT, () => {
    const h = prepareHarness(scenarios[1]), explicit = path.join(PROJECT_TARGET, 'explicit-unsupported-output')
    const prior = path.join(explicit, 'mbox/index.js'); h.put(prior, 'prior explicit bytes'); h.events.length = 0
    const result = h.prepare({ webrefDir: explicit })
    diagnose(t, h, 'explicit-mismatch', result)
    assert.equal(result.error, 'Capture build root mismatch: expected ' + h.buildDir + '; actual ' + explicit)
    assert.equal(h.events.filter(e => ['exec', 'compile', 'write', 'rename', 'mkdir'].includes(e.kind)).length, 0)
    assert.equal(h.files.get(prior).toString(), 'prior explicit bytes')
  }))
  test('selected prior snapshot is preserved and replaced only by actual child output', async t => inDirectory(ROOT, () => {
    const h = prepareHarness(scenarios[2]), prior = path.join(h.buildDir, 'mbox/index.js')
    h.put(prior, 'prior selected bytes'); h.events.length = 0
    const result = h.prepare(); diagnose(t, h, 'prior-snapshot', result); assertPrepared(h, result)
    assert.deepEqual(h.events.filter(e => e.kind === 'rename').map(e => [e.from, e.file]), [[prior, path.join(h.captureRoot, 'prior-build/mbox/index.js')]])
    assert.equal(h.files.get(path.join(h.captureRoot, 'prior-build/mbox/index.js')).toString(), 'prior selected bytes')
    assert.notEqual(h.files.get(prior).toString(), 'prior selected bytes')
  }))
  test('linked selected prior artifact retains fail-closed no-move policy', async t => inDirectory(ROOT, () => {
    const h = prepareHarness(scenarios[2]), prior = path.join(h.buildDir, 'mbox/index.js')
    h.put(prior, 'linked prior bytes'); h.links.add(prior); h.events.length = 0
    const result = h.prepare(); diagnose(t, h, 'linked-prior', result)
    assert.equal(result.error, 'Linked resource: ' + prior)
    assert.equal(h.events.filter(e => ['exec', 'compile', 'write', 'rename', 'mkdir'].includes(e.kind)).length, 0)
  }))
  test('outside-project capture policy is not relaxed', async t => inDirectory(ROOT, () => {
    const h = prepareHarness(scenarios[1]), result = h.prepare({ captureRoot: path.join(path.dirname(ROOT), 'outside-capture') })
    diagnose(t, h, 'outside-policy', result); assert.equal(result.error, 'Capture/build roots must be inside project target')
    assert.equal(h.events.filter(e => ['exec', 'compile', 'write', 'rename', 'mkdir'].includes(e.kind)).length, 0)
  }))
  test('empty target environment retains default preparation', async t => inDirectory(ROOT, () => {
    const h = prepareHarness({ name: 'empty', env: '' }), result = h.prepare()
    diagnose(t, h, 'empty', result); assertPrepared(h, result)
  }))
  for (const mutant of ['oldHelper', 'oldChild']) for (const mode of ['helper', 'cli']) {
    test('counterfactual ' + mutant + ' collapses the ' + mode + ' preparation wire by artifact path', async t => inDirectory(ROOT, () => {
      const h = prepareHarness(scenarios[2], { [mutant]: true }), result = mode === 'helper' ? h.prepare() : h.cli()
      diagnose(t, h, mutant + '-' + mode, result)
      const failedRoot = mutant === 'oldHelper' ? path.join(PROJECT_TARGET, 'webref') : h.buildDir
      assert.ok(result.error?.includes('Fresh build did not recreate every artifact: Cannot read file ' + path.join(failedRoot, 'about/index.css')), result.error)
      assert.throws(() => assertPrepared(h, result), error => error.code === 'ERR_ASSERTION' && error.actual === 1 && error.expected === 0)
      const observed = h.events.filter(e => e.kind === 'compile').map(e => e.file)
      const outputRoot = mutant === 'oldHelper' ? h.buildDir : path.join(PROJECT_TARGET, 'webref')
      assert.deepEqual(observed, SCENES.map(scene => path.join(outputRoot, scene, 'index.js')))
    }))
  }
  test('missing capture and empty synthetic geometry stay FAIL, not acceptance', async t => inDirectory(ROOT, () => {
    const h = prepareHarness(scenarios[1]), result = h.cli([])
    assert.equal(result.status, 1); assert.ok(h.logs.some(line => line.includes('缺少 --browser-results')))
    assert.equal(h.events.filter(e => ['exec', 'compile', 'write', 'rename'].includes(e.kind)).length, 0)
    const compared = h.load(CALLER).compareCaptures({ nativeDir: path.join(h.buildDir, 'no-native-capture'), browserImages: new Map(), log: () => {} })
    assert.equal(compared.pass, 0); assert.ok(compared.fail > 0)
    t.diagnostic('Real current comparator rejects absent native PNGs and empty browser geometry; this fixture is NOT native/browser/Desktop/102-pair acceptance.')
  }))
  test('CLI does not acquire a new output flag', async () => inDirectory(ROOT, () => {
    const h = prepareHarness(scenarios[1]), result = h.cli(['--prepare-browser', h.captureRoot, '--out', h.buildDir])
    assert.equal(result.status, 1); assert.ok(result.error.includes('Unknown argument: --out'))
    assert.equal(h.events.filter(e => ['exec', 'compile', 'write', 'rename'].includes(e.kind)).length, 0)
  }))
}

module.exports = { runBrowserBuilderBoundary }
if (require.main === module) {
  if (process.argv[2] === '--prepare-child-worker') childWorker(JSON.parse(fs.readFileSync(0, 'utf8')))
    .then(result => process.stdout.write(JSON.stringify(result)))
    .catch(error => { console.error(error.stack); process.exitCode = 1 })
  else registerTests()
}
