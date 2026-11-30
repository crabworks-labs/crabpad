const { testTempRoot } = require('../helpers/project-temp.cjs')
const test = require('node:test')
const assert = require('node:assert/strict')
const fs = require('node:fs')
const path = require('node:path')
const crypto = require('node:crypto')
const { spawnSync } = require('node:child_process')
const { readGeneratedMaterials } = require('../../../crabpad-sdk/licenses/generated-materials.cjs')

const ROOT = require('../helpers/repository-root.cjs')
const MATERIALS = 'assets/licenses/generated-components'
const COMPONENT = 'backend/crates/crabpad-runtime/src/vline/native-naive.tbl'
const VERIFIER = 'packages/crabpad-sdk/licenses/generated-materials.cjs'
const record = JSON.parse(fs.readFileSync(path.join(ROOT, MATERIALS, 'generated/components.v1.json')))
const identity = bytes => ({ size: bytes.length, sha256: crypto.createHash('sha256').update(bytes).digest('hex') })

function files(directory) {
  return fs.readdirSync(directory, { withFileTypes: true }).flatMap(entry => {
    const file = path.join(directory, entry.name)
    assert.equal(entry.isSymbolicLink(), false, `material source must not be a link: ${file}`)
    return entry.isDirectory() ? files(file) : [file]
  })
}

function git(cwd, args, options = {}) {
  const env = Object.fromEntries(Object.entries(process.env).filter(([name]) => !name.startsWith('GIT_')))
  const run = spawnSync('git', ['-c', 'core.autocrlf=true', '-c', 'core.safecrlf=false',
    '-c', `core.attributesfile=${path.join(cwd, '../empty-attributes')}`, ...args], {
    cwd, encoding: 'utf8', timeout: 30000, maxBuffer: 4 * 1024 * 1024,
    env: { ...env, GIT_CONFIG_NOSYSTEM: '1' }, ...options,
  })
  assert.equal(run.error, undefined, `git ${args.join(' ')} launch: ${run.error?.message}`)
  assert.equal(run.status, 0, `git ${args.join(' ')} exit=${run.status}: ${run.stderr}`)
  return run.stdout
}

function roundtrip(t, attributes) {
  const tmp = testTempRoot(ROOT)
  fs.mkdirSync(tmp, { recursive: true })
  const directory = fs.mkdtempSync(path.join(tmp, 'material-git-roundtrip-'))
  t.after(() => fs.rmSync(directory, { recursive: true, force: true }))
  fs.writeFileSync(path.join(directory, 'empty-attributes'), '')
  const repository = path.join(directory, 'repository')
  const checkout = path.join(directory, 'checkout')
  fs.mkdirSync(repository)
  fs.mkdirSync(checkout)
  git(repository, ['init', '--quiet'])
  const versionable = new Set(git(ROOT, ['ls-files', '--cached', '--others', '--exclude-standard', '-z']).split('\0'))
  const inputs = record.inputs.filter(row => row.root === 'repo' && versionable.has(row.path))
  const selected = new Set([COMPONENT, VERIFIER, ...inputs.map(row => row.path),
    ...files(path.join(ROOT, 'assets/licenses')).map(file => path.relative(ROOT, file).split(path.sep).join('/'))])
  const before = new Map()
  for (const name of selected) {
    const bytes = fs.readFileSync(path.join(ROOT, name))
    before.set(name, identity(bytes))
    const destination = path.join(repository, name)
    fs.mkdirSync(path.dirname(destination), { recursive: true })
    fs.writeFileSync(destination, bytes, { flag: 'wx' })
  }
  for (const row of inputs) assert.deepEqual(before.get(row.path), row.bytes, `live pinned input ${row.id}: ${row.path}`)
  assert.deepEqual(before.get(COMPONENT), { size: record.component.size, sha256: record.component.sha256 }, 'live component identity')
  assert.deepEqual(before.get(VERIFIER), record.verification.verifier, 'live verifier identity')
  fs.writeFileSync(path.join(repository, '.gitattributes'), attributes)
  git(repository, ['add', '--all'])
  git(repository, ['write-tree'])
  git(repository, ['checkout-index', '--all', '--force', `--prefix=${checkout.split(path.sep).join('/')}/`])
  const after = new Map([...selected].map(name => [name, identity(fs.readFileSync(path.join(checkout, name)))]))
  const changed = [...selected].filter(name => JSON.stringify(before.get(name)) !== JSON.stringify(after.get(name)))
  const worktreeDiff = git(repository, [`--work-tree=${checkout}`, 'diff', '--name-only', '--exit-code'])
  assert.equal(worktreeDiff, '', 'Git index/worktree comparison can hide checkout byte conversion')
  t.diagnostic(`actual Git add/write-tree/checkout-index core.autocrlf=true: files=${selected.size}, pinnedRepoInputs=${inputs.length}, changed=${changed.length}, indexWorktreeDiff=empty`)
  return { before, after, changed, checkout }
}

const attributes = () => fs.readFileSync(path.join(ROOT, '.gitattributes'), 'utf8')
function without(rule) {
  const lines = attributes().split('\n')
  assert.equal(lines.filter(line => line.trim() === rule).length, 1, `one material attribute rule: ${rule}`)
  return lines.filter(line => line.trim() !== rule).join('\n')
}

function sameBytes(result) {
  assert.deepEqual(result.changed, [], result.changed.map(name =>
    `${name}: expected=${JSON.stringify(result.before.get(name))}; actual=${JSON.stringify(result.after.get(name))}`).join('\n'))
}

test('hash-pinned source and material byte identities survive a real Git checkout with autocrlf', t => {
  const result = roundtrip(t, attributes())
  sameBytes(result)
  const snapshot = readGeneratedMaterials(path.join(result.checkout, MATERIALS), fs.readFileSync(path.join(result.checkout, COMPONENT)))
  assert.equal(snapshot.companion.verification.state, 'REPRODUCED_DECLARED_INPUTS_VERIFIED')
})

test('removing license material byte protection really corrupts a clean Git checkout and the reader rejects it', t => {
  const result = roundtrip(t, without('assets/licenses/** -text'))
  const changed = result.changed.filter(name => name.startsWith(`${MATERIALS}/`))
  assert.ok(changed.length > 0, 'negative control must change real material bytes')
  let failure
  try { readGeneratedMaterials(path.join(result.checkout, MATERIALS), fs.readFileSync(path.join(result.checkout, COMPONENT))) }
  catch (error) { failure = error }
  assert.ok(failure?.code?.startsWith('GENERATED_'), `changed material must not pass: ${failure?.message || 'NO_FAILURE'}`)
  t.diagnostic(`negative material: ${changed[0]}; expected=${JSON.stringify(result.before.get(changed[0]))}; actual=${JSON.stringify(result.after.get(changed[0]))}; reader=${failure.code}`)
})

test('removing component table byte protection breaks its pinned identity and the public reader', t => {
  const result = roundtrip(t, without('backend/crates/crabpad-runtime/src/vline/native-*.tbl -text'))
  assert.ok(result.changed.includes(COMPONENT), 'negative control must change the actual table')
  assert.throws(() => readGeneratedMaterials(path.join(result.checkout, MATERIALS), fs.readFileSync(path.join(result.checkout, COMPONENT))),
    error => error.code === 'GENERATED_ASSET_HASH_MISMATCH' && error.componentPath === 'components.tbl')
  t.diagnostic(`negative table: expected=${JSON.stringify(result.before.get(COMPONENT))}; actual=${JSON.stringify(result.after.get(COMPONENT))}; reader=GENERATED_ASSET_HASH_MISMATCH`)
})

test('removing verifier byte protection changes the exact implementation pinned by captured evidence', t => {
  const result = roundtrip(t, without(`${VERIFIER} -text`))
  assert.ok(result.changed.includes(VERIFIER), 'negative control must change the actual verifier')
  assert.notDeepEqual(result.after.get(VERIFIER), record.verification.verifier, 'capture pins implementation bytes, not Git status')
  t.diagnostic(`negative verifier: expected=${JSON.stringify(record.verification.verifier)}; actual=${JSON.stringify(result.after.get(VERIFIER))}`)
})
