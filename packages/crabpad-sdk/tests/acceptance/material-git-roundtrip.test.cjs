const { testTempRoot } = require('../helpers/project-temp.cjs')
const test = require('node:test')
const assert = require('node:assert/strict')
const fs = require('node:fs')
const path = require('node:path')
const crypto = require('node:crypto')
const { spawnSync } = require('node:child_process')

const ROOT = require('../helpers/repository-root.cjs')
const TABLES = ['backend/crates/crabpad-runtime/src/vline/native-naive.tbl', 'backend/crates/crabpad-runtime/src/vline/native-styles.tbl']
const identity = bytes => ({ size: bytes.length, sha256: crypto.createHash('sha256').update(bytes).digest('hex') })

function files(directory) {
  return fs.readdirSync(directory, { withFileTypes: true }).flatMap(entry => {
    const file = path.join(directory, entry.name)
    assert.equal(entry.isSymbolicLink(), false, `license source must not be a link: ${file}`)
    return entry.isDirectory() ? files(file) : [file]
  })
}

function git(cwd, args) {
  const env = Object.fromEntries(Object.entries(process.env).filter(([name]) => !name.startsWith('GIT_')))
  const run = spawnSync('git', ['-c', 'core.autocrlf=true', '-c', 'core.safecrlf=false',
    '-c', `core.attributesfile=${path.join(cwd, '../empty-attributes')}`, ...args], {
    cwd, encoding: 'utf8', timeout: 30000, maxBuffer: 4 * 1024 * 1024,
    env: { ...env, GIT_CONFIG_NOSYSTEM: '1' },
  })
  assert.equal(run.error, undefined, `git ${args.join(' ')} launch: ${run.error?.message}`)
  assert.equal(run.status, 0, `git ${args.join(' ')} exit=${run.status}: ${run.stderr}`)
  return run.stdout
}

// Real Git add → write-tree → checkout-index with core.autocrlf=true: the compiled rule tables
// and the stored license texts must come back byte-identical, or the Rust build would compile a
// different table than the one that was verified.
function roundtrip(t, attributes) {
  const tmp = testTempRoot(ROOT)
  fs.mkdirSync(tmp, { recursive: true })
  const directory = fs.mkdtempSync(path.join(tmp, 'table-git-roundtrip-'))
  t.after(() => fs.rmSync(directory, { recursive: true, force: true }))
  fs.writeFileSync(path.join(directory, 'empty-attributes'), '')
  const repository = path.join(directory, 'repository')
  const checkout = path.join(directory, 'checkout')
  fs.mkdirSync(repository)
  fs.mkdirSync(checkout)
  git(repository, ['init', '--quiet'])
  const selected = new Set([...TABLES,
    ...files(path.join(ROOT, 'assets/licenses')).map(file => path.relative(ROOT, file).split(path.sep).join('/'))])
  const before = new Map()
  for (const name of selected) {
    const bytes = fs.readFileSync(path.join(ROOT, name))
    before.set(name, identity(bytes))
    const destination = path.join(repository, name)
    fs.mkdirSync(path.dirname(destination), { recursive: true })
    fs.writeFileSync(destination, bytes, { flag: 'wx' })
  }
  fs.writeFileSync(path.join(repository, '.gitattributes'), attributes)
  git(repository, ['add', '--all'])
  git(repository, ['write-tree'])
  git(repository, ['checkout-index', '--all', '--force', `--prefix=${checkout.split(path.sep).join('/')}/`])
  const after = new Map([...selected].map(name => [name, identity(fs.readFileSync(path.join(checkout, name)))]))
  const changed = [...selected].filter(name => JSON.stringify(before.get(name)) !== JSON.stringify(after.get(name)))
  assert.equal(git(repository, [`--work-tree=${checkout}`, 'diff', '--name-only', '--exit-code']), '', 'Git index/worktree comparison can hide checkout byte conversion')
  t.diagnostic(`actual Git add/write-tree/checkout-index core.autocrlf=true: files=${selected.size}, changed=${changed.length}`)
  return { before, after, changed }
}

const attributes = () => fs.readFileSync(path.join(ROOT, '.gitattributes'), 'utf8')
const without = rule => {
  const lines = attributes().split('\n')
  assert.equal(lines.filter(line => line.trim() === rule).length, 1, `one attribute rule: ${rule}`)
  return lines.filter(line => line.trim() !== rule).join('\n')
}

test('compiled rule tables and stored license texts survive a real Git checkout with autocrlf', t => {
  const result = roundtrip(t, attributes())
  assert.deepEqual(result.changed, [], result.changed.map(name => `${name}: expected=${JSON.stringify(result.before.get(name))}; actual=${JSON.stringify(result.after.get(name))}`).join('\n'))
})

test('removing the rule-table byte protection really changes the compiled tables on checkout', t => {
  const result = roundtrip(t, without('backend/crates/crabpad-runtime/src/vline/native-*.tbl -text'))
  assert.ok(result.changed.some(name => name.endsWith('.tbl')), `the tables must be the files that changed; changed=${result.changed.join(', ')}`)
})
