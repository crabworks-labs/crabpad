const { testTempRoot } = require('../../../../packages/crabpad-sdk/tests/helpers/project-temp.cjs')
const test = require('node:test')
const assert = require('node:assert/strict')
const fs = require('node:fs')
const path = require('node:path')
const vm = require('node:vm')
const { createRequire } = require('node:module')
const { spawnSync } = require('node:child_process')
const { selectedTarget, cargoTestTarget } = require('../../../../packages/crabpad-sdk/tests/helpers/cargo-target.cjs')
const root = path.resolve(__dirname, '../../../..')

test('test fixture root is the selected Cargo target tmp directory', t => {
  const selected = selectedTarget()
  const base = path.join(selected, 'tmp')
  fs.mkdirSync(base, { recursive: true })
  const project = fs.mkdtempSync(path.join(base, 'project-temp-contract-'))
  t.after(() => fs.rmSync(project, { recursive: true, force: true }))
  const fakeProjectRoot = path.join(project, 'nested', 'project')
  const env = { CARGO_TARGET_DIR: project }
  assert.equal(testTempRoot(fakeProjectRoot, env), path.join(project, 'tmp'))
})
test('layout test fixtures forward the selected scratch and reject the old default before any compile', async () => {
  const source = path.join(root, 'packages/crabpad-sdk/tests/crabpad/acceptance/layout-parity.test.cjs')
  const selected = path.join(root, 'target', 'a different generation')
  const callbacks = new Map(), outputs = []
  const stop = Error('stop at builder boundary; no compiler or browser')
  vm.runInNewContext(fs.readFileSync(source, 'utf8'), {
    __dirname: path.dirname(source), __filename: source, process: { env: { CARGO_TARGET_DIR: selected } },
    require(k) {
      if (k === 'node:test') return (name, fn) => callbacks.set(name, fn)
      if (k === 'node:fs') return { existsSync: () => true, mkdirSync() {}, mkdtempSync: p => p + 'owned' }
      if (k.endsWith('/helpers/cargo-target.cjs')) return { selectedTarget: () => selected }
      if (k === path.join(root, 'packages/crabpad-sdk/crabpad/reference/build-layoutref.cjs')) return { main({ outDir }) { outputs.push(outDir); throw stop } }
      return createRequire(source)(k)
    },
  })
  for (const prefix of ['layout builder is import-safe', 'imported browser results: fail-closed parser']) {
    const body = [...callbacks].find(([name]) => name.startsWith(prefix))[1]
    await assert.rejects(body({ after() {} }), e => e === stop)
  }
  assert.equal(outputs.length, 2)
  for (const output of outputs) assert.ok(output.startsWith(path.join(selected, 'tmp') + path.sep), `wrong layout scratch: ${output}`)
})

test('layout seal and fragment probes allocate their evidence under the same selected target', async () => {
  const target = path.join(testTempRoot(root), 'layout-parity-target'), allocations = []
  const stop = Error('stop before compilation')
  for (const [name, prefix] of [['layout-source-seal', 'actual native bundle A'], ['fragment-layout', 'real Vue Fragment']]) {
    const directory = name === 'layout-source-seal' ? 'packages/crabpad-sdk/tests/crabpad/acceptance' : 'packages/crabpad-sdk/tests/runtime'
    const file = path.join(root, directory, name + '.test.cjs')
    let callback
    vm.runInNewContext(fs.readFileSync(file, 'utf8'), {
      __dirname: path.dirname(file), process: { env: { CARGO_TARGET_DIR: target } },
      require(k) {
        if (k === 'node:test') return (label, fn) => { if (label.startsWith(prefix)) callback = fn }
        if (k === 'node:fs') return { mkdirSync() {}, mkdtempSync(p) { allocations.push(p); throw stop } }
        if (k.endsWith('/helpers/cargo-target.cjs')) return { selectedTarget: () => target, cargoTestTarget: () => path.join(target, 'tools-tests/runtime') }
        if (k.includes('esbuild')) return {}
        if (k.endsWith('ui-build-plugins.cjs')) return { NativeUiCompiler: class {} }
        return createRequire(file)(k)
      },
    })
    await assert.rejects(callback({}), e => e === stop)
  }
  assert.deepEqual(allocations, [path.join(target, 'tmp/batch30-context/layout-source-seal-'), path.join(target, 'tmp/fragment-layout-')])
})

function sourceVerification({ failed = false, drift = false, unreadable = false, missing = false, short = false, launchError = false } = {}) {
  const file = path.join(__dirname, '../../../../packages/crabpad-sdk/tests/runtime/runtime-source-package.test.cjs')
  const registered = new Map(), records = []
  const requireFile = createRequire(file)
  const selected = path.join(testTempRoot(root), 'selected-cargo-contract')
  const selectedTmp = path.join(selected, 'tmp')
  const detached = path.join(selected, 'tools-tests', 'source-package')
  const work = path.join(selectedTmp, 'runtime-source-package-controlled', 'workspace')
  const sourcePath = path.join(work, 'crates/crabpad-runtime/src/lib.rs')
  // The detached run now enumerates (--list), classifies (metadata + source scan), inventories
  // (JSON compiler-artifacts) and then executes the non-GPU test executables directly. Six
  // binaries with sixty listed tests each sit above every denominator gate; `short` keeps one.
  const binaries = Array.from({ length: short ? 1 : 6 }, (_, index) => `crabpad_runtime-fixture${index}.exe`)
  const executable = name => path.join(detached, 'debug/deps', name)
  let compiled = false
  const fakeFs = {
    ...fs,
    mkdirSync() {}, cpSync() {}, copyFileSync() {},
    mkdtempSync: prefix => prefix + 'controlled',
    writeFileSync: (file, text) => records.push({ file, text }),
    existsSync: file => file.startsWith(path.join(selected, 'release')) && !(missing && file.endsWith('crabpad-native.exe')),
    readFileSync(file) {
      if (missing && file.endsWith('crabpad-native.exe')) throw new Error('ENOENT selected native executable')
      if (unreadable && file.endsWith('crabpad-native.exe')) throw new Error('EACCES selected native executable')
      return Buffer.from(compiled && drift && file.endsWith('crabpad-native.exe') ? 'changed binary' : 'original binary')
    },
  }
  vm.runInNewContext(fs.readFileSync(file, 'utf8'), {
    __dirname: path.dirname(file), __filename: file, process: { ...process, env: { ...process.env, CARGO_TARGET_DIR: selected } }, console,
    require(name) {
      if (name === 'node:test') return (name, options, body) => registered.set(name, body || options)
      if (name === 'node:fs') return fakeFs
      if (name === '../helpers/project-temp.cjs') return { testTempRoot: () => selectedTmp }
      if (name === '../../testing/resource-lock.cjs') return { withResourceLockSync(resource, operation) { return operation() } }
      if (name === 'node:child_process') return { spawnSync(command, args, options) {
        if (command !== 'cargo') {
          // Direct execution of an enumerated non-GPU test executable, cwd = package root.
          assert.ok(binaries.includes(path.basename(command)), `unexpected executable ${command}`)
          assert.equal(options.cwd, path.dirname(path.dirname(sourcePath)))
          return {
            status: failed ? 101 : 0,
            stdout: failed ? 'test selection_host FAILED\ntest result: FAILED. 58 passed; 1 failed; 0 ignored;' : 'test result: ok. 60 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s',
            stderr: failed ? 'selection actual empty; expected emoji' : '',
          }
        }
        assert.equal(options.env.CARGO_TARGET_DIR, detached)
        if (launchError) return { status: null, stdout: '', stderr: '', error: new Error('synthetic launch failure') }
        if (args.includes('--list')) {
          return {
            status: 0,
            stdout: binaries.map((name, index) => Array.from({ length: 60 }, (_, n) => `case_${index}_${n}: test`).join('\n') + '\n60 tests, 0 benchmarks\n').join(''),
            stderr: binaries.map(name => `     Running unittests src/lib.rs (${executable(name)})`).join('\n') + '\n',
          }
        }
        if (args[0] === 'metadata') {
          return { status: 0, stderr: '', stdout: JSON.stringify({ packages: [{ name: 'crabpad-runtime',
            manifest_path: path.join(work, 'crates/crabpad-runtime/Cargo.toml'),
            targets: [{ kind: ['lib'], name: 'crabpad_runtime', src_path: sourcePath }] }] }) }
        }
        if (!compiled) { compiled = true; return { status: 0, stdout: '', stderr: '' } }
        if (args.includes('--message-format=json')) {
          return { status: 0, stderr: '', stdout: binaries.map(name => JSON.stringify({ reason: 'compiler-artifact', executable: executable(name),
            profile: { test: true }, target: { src_path: sourcePath } })).join('\n') + '\n' }
        }
        throw new Error(`unexpected cargo invocation: ${args.join(' ')}`)
      } }
      return requireFile(name)
    },
  }, { filename: file })
  let failure
  try {
    const body = registered.get('runtime, assets and style compiler compile and test after copying only their source packages')
    assert.equal(typeof body, 'function', 'actual detached all-targets test must be selected')
    body({ diagnostic() {} })
  } catch (error) { failure = error }
  return { failure, records }
}

test('detached source verification reports child failure and binary drift together', () => {
  const { failure, records } = sourceVerification({ failed: true, drift: true })
  assert.ok(failure, 'both negative controls must fail the real verifier test')
  assert.match(failure.message, /selection_host FAILED/)
  assert.match(failure.message, /101/)
  assert.match(failure.message, /selected binary changed:.*crabpad-native\.exe/)
  assert.ok(records.some(row => row.file.endsWith('target-identity.json')))
  const verdict = JSON.parse(records.find(row => row.file.endsWith('verdict.json')).text)
  assert.ok(verdict.failures.some(message => message.includes('exit=101')))
  assert.ok(verdict.failures.some(message => message.includes('selected binary changed')))
})

for (const [name, controls, expected, absent] of [
  ['child failure only', { failed: true }, /selection_host FAILED/, /selected binary changed/],
  ['binary drift only', { drift: true }, /selected binary changed/, /exit=101/],
  ['unreadable selected input', { unreadable: true }, /selected input unreadable before:.*crabpad-native\.exe.*EACCES/, /exit=101/],
  ['missing selected input', { missing: true }, /selected input unreadable before:.*crabpad-native\.exe.*ENOENT/, /exit=101/],
  ['insufficient target coverage', { short: true }, /target coverage incomplete/, /selected binary changed/],
  ['launch error', { launchError: true }, /launch\/error: synthetic launch failure/, /selected binary changed/],
]) {
  test(`detached source verdict attributes ${name}`, () => {
    const { failure } = sourceVerification(controls)
    assert.ok(failure)
    assert.match(failure.message, expected)
    assert.doesNotMatch(failure.message, absent)
  })
}

test('detached source verdict accepts complete clean child output and stable selected inputs', () => {
  const { failure, records } = sourceVerification()
  assert.equal(failure, undefined)
  assert.deepEqual(JSON.parse(records.find(row => row.file.endsWith('verdict.json')).text).failures, [])
})

// This observes the actual test's subprocess arguments, not the renderer. Real
// Cargo/QuickJS/GPU execution stays in those suites and must still pass separately.
test('component-tree test builds away from the selected product binaries', () => {
  const file = path.join(__dirname, '../../../../packages/crabpad-sdk/tests/runtime/runtime-boundary.test.cjs')
  const registered = new Map(), commands = []
  const requireFile = createRequire(file)
  const selected = path.join(testTempRoot(root), 'selected-cargo-contract')
  const environment = { ...process.env, CARGO_TARGET_DIR: selected }
  vm.runInNewContext(fs.readFileSync(file, 'utf8'), {
    __dirname: path.dirname(file), __filename: file, process: { ...process, env: environment }, console,
    require(name) {
      if (name === 'node:test') return (name, body) => registered.set(name, body)
      if (name === 'node:child_process') return { spawnSync(command, args, options) {
        commands.push({ command, args, options })
        return { status: 0, error: undefined, stdout: 'test result: ok. 1 passed; 0 failed;', stderr: '' }
      } }
      return requireFile(name)
    },
  }, { filename: file })
  registered.get('standalone component tree isolates styles and image resources')({ diagnostic() {} })
  assert.equal(commands.length, 1)
  assert.equal(commands[0].command, 'cargo')
  assert.equal(commands[0].options.env.CARGO_TARGET_DIR, path.join(selected, 'tools-tests/runtime'))
  assert.equal(environment.CARGO_TARGET_DIR, selected, 'product selection must not be globally rewritten')
})

test('relative selected target follows the repository from checkout, backend and foreign caller directories', () => {
  const helper = path.join(__dirname, '../../../../packages/crabpad-sdk/tests/helpers/cargo-target.cjs')
  for (const cwd of [root, path.join(root, 'backend'), path.dirname(root)]) {
    const child = spawnSync(process.execPath, ['-e', `const h=require(${JSON.stringify(helper)}); console.log(JSON.stringify({ selected:h.selectedTarget(), test:h.cargoTestTarget('runtime') }))`], {
      cwd, encoding: 'utf8', env: { ...process.env, CARGO_TARGET_DIR: 'target/frozen' },
    })
    assert.ifError(child.error)
    assert.equal(child.status, 0, child.stderr)
    assert.deepEqual(JSON.parse(child.stdout), {
      selected: path.join(root, 'target/frozen'), test: path.join(root, 'target/frozen/tools-tests/runtime'),
    }, cwd)
  }
})

test('Cargo test families resolve below their selected target without changing product selection', () => {
  const selected = path.join(root, 'target/dev/selected with space')
  const env = { CARGO_TARGET_DIR: selected }
  assert.equal(selectedTarget({}), path.join(root, 'target'))
  assert.equal(selectedTarget({ CARGO_TARGET_DIR: 'target/dev/relative' }), path.resolve('target/dev/relative'))
  for (const family of ['runtime', 'product', 'starter-hmr']) {
    assert.equal(cargoTestTarget(family, env), path.join(selected, 'tools-tests', family))
  }
  assert.deepEqual(env, { CARGO_TARGET_DIR: selected })
  for (const family of ['', '..', '../release', 'runtime/../../release']) assert.throws(() => cargoTestTarget(family, env), /Unknown Cargo test family/)
})
