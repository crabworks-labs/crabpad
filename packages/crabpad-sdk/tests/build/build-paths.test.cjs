'use strict'
const test = require('node:test')
const assert = require('node:assert/strict')
const path = require('node:path')
const { resolveBuildPaths, assertPlainTree } = require('../../../../packages/crabpad-sdk/crabpad/lib/build-paths.cjs')
const { testTempRoot } = require('../../../../packages/crabpad-sdk/tests/helpers/project-temp.cjs')

const ROOT = path.resolve(__dirname, '../../../..')

test('build paths are checkout-rooted for unset, empty, relative and absolute target values', () => {
  const base = path.resolve(ROOT, 'target/tmp/path-fixture')
  for (const selected of [undefined, '', 'target/tmp/path-fixture', base]) {
    const result = resolveBuildPaths(ROOT, '', { CARGO_TARGET_DIR: selected })
    const expected = selected ? path.resolve(ROOT, selected) : path.join(ROOT, 'target')
    assert.equal(result.target, expected)
    assert.equal(result.bundles, path.join(expected, 'bundles'))
    assert.equal(result.distribution, path.join(expected, 'dist-app'))
    assert.equal(result.package, path.join(expected, 'dist-app', 'crabpad-vline'))
    assert.equal(result.installer, path.join(expected, 'installer'))
    assert.equal(result.productManifest, path.join(ROOT, 'backend/Cargo.toml'))
  }
})

test('target path rejects root, repository, ancestor, and source-owned directories', () => {
  for (const target of ['.', '..', 'backend', 'backend/build', 'ui/tests', 'tools', '.tmp/evidence', 'packages/crabpad-sdk', 'tests/acceptance']) {
    assert.throws(() => resolveBuildPaths(ROOT, '', { CARGO_TARGET_DIR: target }), /cannot|source|root|repository/i, target)
  }
})

test('package output must stay under the selected target and cannot overlap build inputs', () => {
  for (const output of ['outside', 'target', 'target/release', 'target/release/pkg', 'target/bundles', 'target/bundles/pkg']) {
    assert.throws(() => resolveBuildPaths(ROOT, output, {}), /under|overlap|input/i, output)
  }
  const result = resolveBuildPaths(ROOT, 'target/tmp/custom-dist', {})
  assert.equal(result.distribution, path.join(ROOT, 'target/tmp/custom-dist'))
})

test('cleanup rejects a symlink/reparse entry before descending into build outputs', t => {
  const fs = require('node:fs')
  const temp = fs.mkdtempSync(path.join(testTempRoot(ROOT), 'build-path-link-'))
  const target = path.join(temp, 'target')
  const outside = path.join(temp, 'outside')
  fs.mkdirSync(target); fs.mkdirSync(outside)
  fs.writeFileSync(path.join(outside, 'keep.txt'), 'keep')
  try {
    fs.symlinkSync(outside, path.join(target, 'linked'), 'junction')
    assert.throws(() => assertPlainTree(target), /link|reparse/i)
    assert.equal(fs.readFileSync(path.join(outside, 'keep.txt'), 'utf8'), 'keep')
  } finally {
    fs.rmSync(temp, { recursive: true, force: true })
  }
})
test('cleanup rejects a reparse point in any ancestor of the selected build directory', t => {
  const fs = require('node:fs')
  const temp = fs.mkdtempSync(path.join(testTempRoot(ROOT), 'build-path-parent-link-'))
  const real = path.join(temp, 'real')
  const alias = path.join(temp, 'alias')
  fs.mkdirSync(real)
  try {
    fs.symlinkSync(real, alias, 'junction')
    assert.throws(() => assertPlainTree(path.join(alias, 'target')), /link|reparse/i)
  } finally {
    fs.rmSync(temp, { recursive: true, force: true })
  }
})
