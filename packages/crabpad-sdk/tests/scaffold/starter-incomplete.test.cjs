'use strict'
const test = require('node:test')
const assert = require('node:assert/strict')
const fs = require('node:fs')
const path = require('node:path')
const { spawnSync } = require('node:child_process')
const { testTempRoot } = require('../helpers/project-temp.cjs')
const { NativeProject } = require('../../project/scaffold-project.cjs')

const ROOT = require('../helpers/repository-root.cjs')
const CLI = path.join(ROOT, 'packages/crabpad-sdk/cli/crabpad-sdk.cjs')

// create-scaffold leaves INCOMPLETE.txt behind when generation fails; every entry point must
// refuse such a root before doing any bundler, compiler or native work (no silent reuse).
test('build entry rejects an incomplete starter root before any work', async t => {
  const root = fs.mkdtempSync(path.join(testTempRoot(ROOT), 'starter-incomplete-'))
  t.after(() => fs.rmSync(root, { recursive: true, force: true }))
  fs.writeFileSync(path.join(root, 'INCOMPLETE.txt'), 'Starter generation incomplete\n')
  // No native/ directory at all: the marker check must fire before anything is required.
  const project = new NativeProject(root)
  assert.throws(() => project.assertComplete(), error => error.code === 'STARTER_INCOMPLETE' && error.issues?.[0]?.kind === 'starter')
  await assert.rejects(project.build(), error => error.code === 'STARTER_INCOMPLETE')
  assert.deepEqual(fs.readdirSync(root), ['INCOMPLETE.txt'], 'nothing is written into an incomplete root')
})

test('SDK CLI refuses to run project commands inside an incomplete root', t => {
  const root = fs.mkdtempSync(path.join(testTempRoot(ROOT), 'starter-incomplete-cli-'))
  t.after(() => fs.rmSync(root, { recursive: true, force: true }))
  fs.writeFileSync(path.join(root, 'INCOMPLETE.txt'), 'Starter generation incomplete\n')
  const result = spawnSync(process.execPath, [CLI, 'dev'], { cwd: root, encoding: 'utf8', timeout: 30000 })
  assert.ifError(result.error)
  assert.equal(result.status, 1)
  assert.match(result.stderr, /STARTER_INCOMPLETE/)
  assert.deepEqual(fs.readdirSync(root), ['INCOMPLETE.txt'])
})

test('a complete root has no marker and passes the completeness check', t => {
  const root = fs.mkdtempSync(path.join(testTempRoot(ROOT), 'starter-complete-'))
  t.after(() => fs.rmSync(root, { recursive: true, force: true }))
  assert.doesNotThrow(() => new NativeProject(root).assertComplete())
})
