const { testTempRoot } = require('../../../../packages/crabpad-sdk/tests/helpers/project-temp.cjs')
const test = require('node:test')
const assert = require('node:assert/strict')
const fs = require('node:fs')
const path = require('node:path')
const evidence = require('../../../../packages/crabpad-sdk/crabpad/lib/incremental-evidence.cjs')
const root = path.resolve(__dirname, '../../../..')

function fixture(t) {
  const directory = fs.mkdtempSync(path.join(testTempRoot(root), 'incremental-evidence-'))
  t.after(() => fs.rmSync(directory, { recursive: true, force: true }))
  const source = path.join(directory, 'batch')
  fs.mkdirSync(source)
  fs.mkdirSync(path.join(source, 'nested'))
  fs.writeFileSync(path.join(source, 'verdict.txt'), 'INCREMENTAL_NOT_RELEASE\n')
  fs.writeFileSync(path.join(source, 'nested/run.log'), 'PASS actual=14x14 expected=14x14\n')
  return { directory, source }
}

test('incremental evidence seals all files except its own inventory and verifies a new archive', t => {
  const { directory, source } = fixture(t)
  const sealed = evidence.seal(source)
  assert.equal(sealed.files, 2)
  assert.equal(sealed.mismatches, 0)
  assert.deepEqual(Object.keys(JSON.parse(fs.readFileSync(path.join(source, 'checksums.json'), 'utf8')).files), ['nested/run.log', 'verdict.txt'])
  const destination = path.join(directory, 'archive')
  assert.deepEqual(evidence.archive(source, destination), sealed)
  assert.deepEqual(evidence.check(destination), sealed)
  assert.throws(() => evidence.archive(source, destination), /already exists/)
  assert.throws(() => evidence.seal(source), /already sealed/)
})

for (const [name, mutate] of [
  ['changed log', source => fs.appendFileSync(path.join(source, 'nested/run.log'), 'FAIL\n')],
  ['missing log', source => fs.unlinkSync(path.join(source, 'nested/run.log'))],
  ['new log', source => fs.writeFileSync(path.join(source, 'unexpected.log'), 'late output')],
  ['nested transient name', source => fs.writeFileSync(path.join(source, 'nested/archive-seal.log'), 'cannot be silently excluded')],
]) {
  test(`incremental evidence rejects ${name} and does not write an archive`, t => {
    const { directory, source } = fixture(t)
    evidence.seal(source)
    mutate(source)
    assert.throws(() => evidence.check(source), /checksum mismatch/)
    const destination = path.join(directory, 'must-not-exist')
    assert.throws(() => evidence.archive(source, destination), /checksum mismatch/)
    assert.equal(fs.existsSync(destination), false)
  })
}

test('input snapshots preserve exact bytes and reject changes, duplicates or traversal', t => {
  const { directory, source } = fixture(t)
  const input = path.join(directory, 'input.rs')
  fs.writeFileSync(input, 'const WIDTH: u32 = 14;\n')
  const before = evidence.snapshot({ root: directory, directory: source, selected: [input], phase: 'before' })
  assert.equal(before.inputs, 1)
  assert.equal(fs.readFileSync(path.join(source, 'final-inputs/input.rs'), 'utf8'), fs.readFileSync(input, 'utf8'))
  fs.appendFileSync(input, 'const HEIGHT: u32 = 100;\n')
  assert.throws(() => evidence.snapshot({ root: directory, directory: source, selected: [input], phase: 'after' }), /input drift/)
  assert.deepEqual(JSON.parse(fs.readFileSync(path.join(source, 'input-drift.json'), 'utf8')), ['input.rs'])
  assert.throws(() => evidence.snapshot({ root: directory, directory: source, selected: [input, input], phase: 'before' }), /EEXIST|Duplicate/)
  assert.throws(() => evidence.snapshot({ root: source, directory: source, selected: [input], phase: 'before' }), /outside root/)
})

test('unchanged input snapshot has an exact empty drift list', t => {
  const { directory, source } = fixture(t)
  const input = path.join(directory, 'input.rs')
  fs.writeFileSync(input, 'const WIDTH: u32 = 14;\n')
  const options = { root: directory, directory: source, selected: [input] }
  evidence.snapshot({ ...options, phase: 'before' })
  assert.deepEqual(evidence.snapshot({ ...options, phase: 'after' }), { inputs: 1, phase: 'after' })
  assert.deepEqual(JSON.parse(fs.readFileSync(path.join(source, 'input-drift.json'), 'utf8')), [])
})

test('final input identity includes pinned license originals and provenance, not only code and executables', () => {
  const target = path.join(root, 'target')
  const files = evidence.inputFiles(root, target)
  for (const name of ['assets/licenses/sources.json', 'assets/licenses/rquickjs-sys-0.14.0-QUICKJS-LICENSE.txt',
    'assets/licenses/rquickjs-sys-0.14.0-UNICODE-LICENSE.txt', 'assets/licenses/css-render-0.15.14-release.json']) {
    assert.ok(files.includes(path.join(root, name)), `missing sealed build input: ${name}`)
  }
})

test('final input identity includes every owning crate manifest, backend tool and test fixture after relocation', () => {
  const files = evidence.inputFiles(root, path.join(root, 'target'))
  for (const name of ['backend/Cargo.toml', 'backend/build.rs', 'backend/src/main.rs',
    'backend/crates/crabpad-host/src/appshell/bridge.rs', 'backend/crates/crabpad-host/src/appshell/shotreg.rs',
    'backend/crates/crabpad-assets/Cargo.toml', 'backend/crates/crabpad-editor/Cargo.toml',
    'backend/crates/crabpad-meeting/Cargo.toml', 'backend/crates/crabpad-plugins/Cargo.toml',
    'backend/crates/crabpad-runtime/Cargo.toml', 'backend/crates/crabpad-store/Cargo.toml',
    'backend/crates/crabpad-stylec/Cargo.toml', 'backend/crates/crabpad-text/Cargo.toml',
    'backend/crates/crabpad-tools/Cargo.toml', 'backend/crates/crabpad-workspace/Cargo.toml',
    'packages/crabpad-sdk/licenses/generated-materials.cjs', 'packages/crabpad-sdk/crabpad/tools/materials/check-generated-modules.cjs',
    'packages/crabpad-sdk/tests/scaffold/generated-materials.test.cjs', 'packages/crabpad-sdk/tests/fixtures/controls.vue',
    'packages/crabpad-sdk/tests/scaffold/distribution.test.cjs', 'packages/crabpad-sdk/cli/crabpad-sdk.cjs',
    'packages/crabpad-sdk/templates/vue/tests/counter.test.mjs',
    '.cargo/config.toml', 'ui/package-lock.json']) {
    assert.ok(files.includes(path.join(root, name)), `missing relocated input: ${name}`)
  }
  assert.equal(files.some(file => file.startsWith(path.join(root, 'src') + path.sep)), false)
})

test('evidence inventories SDK sources without traversing its work or publish directories', t => {
  const { directory } = fixture(t)
  const sourceFile = path.join(directory, 'packages/crabpad-sdk/fixture.cjs')
  for (const name of ['backend', 'ui/native', 'ui/src', 'ui/tests', 'packages/crabpad-sdk', 'assets/fonts', 'assets/licenses']) {
    fs.mkdirSync(path.join(directory, name), { recursive: true })
  }
  fs.writeFileSync(sourceFile, 'SDK test fixture')
  fs.symlinkSync(path.dirname(sourceFile), path.join(directory, 'packages/target'), 'junction')
  const artifact = path.join(directory, 'packages/.artifacts/crabpad-sdk/sdk.manifest.json')
  fs.mkdirSync(path.dirname(artifact), { recursive: true })
  fs.writeFileSync(artifact, '{}')
  const inputs = evidence.inputFiles(directory, path.join(directory, 'target'))
  assert.ok(inputs.includes(sourceFile))
  assert.ok(!inputs.includes(artifact))
})

test('evidence checksum inventory rejects malformed schema and missing inventory', t => {
  const { source } = fixture(t)
  assert.throws(() => evidence.check(source), /ENOENT/)
  fs.writeFileSync(path.join(source, 'checksums.json'), JSON.stringify({ schemaVersion: 2, files: {} }))
  assert.throws(() => evidence.check(source), /Invalid evidence checksum/)
})
