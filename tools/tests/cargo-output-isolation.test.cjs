const test = require('node:test')
const assert = require('node:assert/strict')
const fs = require('node:fs')
const path = require('node:path')
const vm = require('node:vm')
const { createRequire } = require('node:module')
const { spawnSync } = require('node:child_process')
const { selectedTarget, cargoTestTarget } = require('./helpers/cargo-target.cjs')
const root = path.resolve(__dirname, '../..')

function sourceVerification({ failed = false, drift = false, unreadable = false, missing = false, short = false, launchError = false } = {}) {
  const file = path.join(__dirname, 'runtime-source-package.test.cjs')
  const registered = new Map(), records = []
  const requireFile = createRequire(file)
  const selected = path.join(root, 'target/tmp/selected-cargo-contract')
  let compiled = false
  const fakeFs = {
    ...fs,
    mkdirSync() {}, cpSync() {}, copyFileSync() {},
    mkdtempSync: () => path.join(root, 'target/tmp/controlled-source-package'),
    writeFileSync: (file, text) => records.push({ file, text }),
    existsSync: file => file.startsWith(path.join(selected, 'release')) && !(missing && file.endsWith('crabpad-native.exe')),
    readFileSync(file) {
      if (missing && file.endsWith('crabpad-native.exe')) throw new Error('ENOENT selected native executable')
      if (unreadable && file.endsWith('crabpad-native.exe')) throw new Error('EACCES selected native executable')
      return Buffer.from(compiled && drift && file.endsWith('crabpad-native.exe') ? 'changed binary' : 'original binary')
    },
  }
  vm.runInNewContext(fs.readFileSync(file, 'utf8'), {
    __dirname, __filename: file, process: { ...process, env: { ...process.env, CARGO_TARGET_DIR: selected } }, console,
    require(name) {
      if (name === 'node:test') return (name, options, body) => registered.set(name, body || options)
      if (name === 'node:fs') return fakeFs
      if (name === 'node:child_process') return { spawnSync(command, args) {
        assert.equal(command, 'cargo')
        if (args.includes('--no-run')) return { status: 0, stdout: '', stderr: '' }
        compiled = true
        return {
          status: failed ? 101 : 0, error: launchError ? new Error('synthetic launch failure') : undefined,
          stdout: failed ? 'test selection_host FAILED\ntest result: FAILED. 58 passed; 1 failed;' : 'test result: ok. 50 passed; 0 failed;\n'.repeat(short ? 1 : 6),
          stderr: failed ? 'selection actual empty; expected emoji' : '',
        }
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
  assert.ok(verdict.failures.some(message => message.includes('child exit=101')))
  assert.ok(verdict.failures.some(message => message.includes('selected binary changed')))
})

for (const [name, controls, expected, absent] of [
  ['child failure only', { failed: true }, /selection_host FAILED/, /selected binary changed/],
  ['binary drift only', { drift: true }, /selected binary changed/, /child exit=/],
  ['unreadable selected input', { unreadable: true }, /selected input unreadable before:.*crabpad-native\.exe.*EACCES/, /child exit=/],
  ['missing selected input', { missing: true }, /selected input unreadable before:.*crabpad-native\.exe.*ENOENT/, /child exit=/],
  ['insufficient target coverage', { short: true }, /target coverage incomplete/, /selected binary changed/],
  ['launch error', { launchError: true }, /child launch\/error: synthetic launch failure/, /selected binary changed/],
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
  const file = path.join(__dirname, 'runtime-boundary.test.cjs')
  const registered = new Map(), commands = []
  const requireFile = createRequire(file)
  const selected = path.join(root, 'target/tmp/selected-cargo-contract')
  const environment = { ...process.env, CARGO_TARGET_DIR: selected }
  vm.runInNewContext(fs.readFileSync(file, 'utf8'), {
    __dirname, __filename: file, process: { ...process, env: environment }, console,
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
  const helper = path.join(__dirname, 'helpers/cargo-target.cjs')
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
