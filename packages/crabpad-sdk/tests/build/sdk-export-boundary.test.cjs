'use strict'
const test = require('node:test')
const assert = require('node:assert/strict')
const fs = require('node:fs')
const path = require('node:path')
const { packageSdk, assertCandidateOutput } = require('../../cli/package-sdk.cjs')

const ROOT = path.resolve(__dirname, '../../../..')

// Candidate exports never land in the packages source tree; the only place
// they may occupy under packages is the SDK build workspace (<sdk target>/tmp
// during sdk:build and the SDK suite's fixtures), which every sdk:build clears.
test('candidate exports are refused anywhere under packages outside the SDK build workspace', () => {
  for (const output of ['packages/crabpad-sdk-win-x64', 'packages/crabpad-sdk-win-x64-candidate-20261130-r8',
    'packages/crabpad-sdk/export', 'packages/target-other/exports/candidate', 'packages/.artifacts/crabpad-sdk']) {
    const directory = path.join(ROOT, output)
    assert.throws(() => assertCandidateOutput(directory), /outside packages/, output)
    assert.throws(() => assertCandidateOutput(output, { CARGO_TARGET_DIR: '' }), /outside packages/, output)
  }
  const refused = path.join(ROOT, 'packages/crabpad-sdk-win-x64-boundary-probe')
  assert.throws(() => packageSdk(refused), /outside packages/)
  assert.equal(fs.existsSync(refused), false, 'a refused export must not create its directory')
})

test('candidate exports may use the SDK build workspace selected for sdk:build', () => {
  const workspace = path.join(ROOT, 'packages/target')
  for (const output of ['packages/target/tmp/sdk-export', 'packages/target/tmp/starter-e2e-abc123/local sdk']) {
    assert.equal(assertCandidateOutput(path.join(ROOT, output)), path.join(ROOT, output))
  }
  assert.equal(assertCandidateOutput(path.join(workspace, 'tmp', 'sdk-export'), { CARGO_TARGET_DIR: 'packages/target' }),
    path.join(workspace, 'tmp', 'sdk-export'))
  assert.equal(assertCandidateOutput('packages/target/tmp/sdk-export', { CARGO_TARGET_DIR: path.join(ROOT, 'packages/target') }),
    path.join(workspace, 'tmp', 'sdk-export'))
  // The workspace root itself is the Cargo target, not an export location.
  assert.throws(() => assertCandidateOutput(workspace), /outside packages/)
  // Outside packages nothing changes: sibling scratch directories stay allowed.
  const isolated = path.join(path.dirname(ROOT), 'test-build-target', 'tmp', 'sdk-export')
  assert.equal(assertCandidateOutput(isolated), isolated)
  assert.equal(assertCandidateOutput(isolated, { CARGO_TARGET_DIR: path.join(path.dirname(ROOT), 'test-build-target') }), isolated)
})
