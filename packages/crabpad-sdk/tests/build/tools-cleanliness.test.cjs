'use strict'
const test = require('node:test')
const assert = require('node:assert/strict')
const fs = require('node:fs')
const path = require('node:path')

const ROOT = path.resolve(__dirname, '../../../..')
const TOOLS = path.join(ROOT, 'tools')
const ROOT_TESTS = path.join(ROOT, 'tests')
const ROOT_TEMPLATES = path.join(ROOT, 'templates')
const SDK_TEMPLATE = path.join(ROOT, 'packages/crabpad-sdk/templates/vue')
const PROFILE = path.join(ROOT, 'packages/crabpad-sdk/crabpad')
const BACKEND_TOOLS = path.join(ROOT, 'backend/tools')

test('repository root contains no tests or tools directories', () => {
  assert.equal(fs.existsSync(TOOLS), false, 'shared implementations belong to the SDK')
  assert.equal(fs.existsSync(ROOT_TESTS), false, 'repository acceptance tests belong to the SDK test tree')
  assert.equal(fs.existsSync(ROOT_TEMPLATES), false, 'starter templates belong to the SDK source tree')
  assert.ok(fs.existsSync(path.join(SDK_TEMPLATE, 'crabpad.config.cjs')), 'the SDK owns the Vue starter template')

  const files = []
  const visit = dir => {
    for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
      const full = path.join(dir, entry.name)
      if (entry.isDirectory()) visit(full)
      else files.push(path.relative(PROFILE, full).replace(/\\/g, '/'))
    }
  }
  visit(PROFILE)
  assert.deepEqual(files.filter(file => file.toLowerCase().endsWith('.ps1')), [])
  assert.ok(!files.some(file => /(?:^|\/)tests(?:\/|$)/i.test(file)), 'tool sources must not own test directories')
  assert.equal(fs.existsSync(BACKEND_TOOLS), false, 'tool implementations belong to the SDK CrabPad profile')
  for (const tool of [
    'tools/asr/model_parts.py',
    'tools/check/check-coverage-tools.py',
    'tools/generate/gen-icon.py',
    'tools/generate/port-fns.py',
    'tools/materials/capture-generated-components.cjs',
    'tools/materials/check-generated-modules.cjs',
    'tools/materials/collect-generated-components.cjs',
    'tools/materials/trace-generated-modules.cjs',
    'tools/vue-nativec/extract-naive.mjs',
    'tools/vue-nativec/radio-decoration.mjs',
    'tools/vue-nativec/tbl.mjs',
  ]) assert.ok(files.includes(tool), `CrabPad tool implementation missing from SDK: ${tool}`)

  for (const wrapper of [
    'css-capabilities.cjs', 'framework-capabilities.cjs', 'generated-materials.cjs',
    'license-materials.cjs', 'license-supplement.cjs', 'scaffold-dev.cjs',
    'scaffold-package.cjs', 'scaffold-project.cjs', 'scaffold-watch.cjs',
  ]) assert.ok(!files.includes('lib/' + wrapper), `backend compatibility shim remains: ${wrapper}`)
  assert.ok(files.includes('package/package-scaffold.cjs'), 'scaffold candidate packaging belongs with package tools')
  assert.ok(!files.includes('scaffold/package-scaffold.cjs'), 'single-command tools/scaffold directory must be removed')
  assert.ok(fs.existsSync(path.join(ROOT, 'packages/crabpad-sdk/cli/package-sdk.cjs')), 'SDK export command belongs to the SDK CLI')
  assert.equal(fs.existsSync(path.join(TOOLS, 'package-sdk.cjs')), false, 'SDK export command must not be duplicated at the tools root')
})

test('repository discovery includes every UI and SDK test once', () => {
  const { discoverRepositoryTests } = require('../../crabpad/check/test.cjs')
  const uiTests = 'ui/tests'
  const sdkTests = 'packages/crabpad-sdk/tests'
  const names = root => fs.readdirSync(path.join(ROOT, root), { withFileTypes: true })
    .map(entry => entry.name).sort()
  assert.deepEqual(names(sdkTests), ['acceptance', 'build', 'compiler', 'crabpad', 'fixtures', 'helpers', 'package', 'runtime', 'scaffold', 'testing'])
  const uiSuites = fs.readdirSync(path.join(ROOT, uiTests), { withFileTypes: true })
  assert.ok(uiSuites.every(entry => entry.isFile() && /^[a-z][a-z-]*\.test\.mjs$/.test(entry.name)),
    'UI tests only hold business suites')
  for (const name of ['documents', 'form-controls', 'meeting', 'preview', 'search-in-files']) {
    assert.ok(uiSuites.some(entry => entry.name === `${name}.test.mjs`), `missing UI business suite: ${name}`)
  }

  const independentlyListed = [uiTests, sdkTests].flatMap(directory => {
    const entries = fs.readdirSync(path.join(ROOT, directory), { recursive: true, withFileTypes: true })
    return entries.filter(entry => entry.isFile() && /\.test\.[cm]js$/.test(entry.name))
      .map(entry => path.relative(ROOT, path.join(entry.parentPath, entry.name)).split(path.sep).join('/'))
  })
  const discovered = discoverRepositoryTests()
  assert.deepEqual([...discovered].sort(), independentlyListed.sort())
  for (const [suite, owner] of [
    ['runtime/native-events.test.cjs', sdkTests],
    ['compiler/css-diagnostics.test.cjs', sdkTests],
    ['testing/unified-test-runner.test.cjs', sdkTests],
    ['scaffold/distribution.test.cjs', sdkTests],
    ['build/build-all.test.cjs', sdkTests],
    ['crabpad/acceptance/preview-assets.test.cjs', sdkTests],
  ]) assert.ok(discovered.includes(`${owner}/${suite}`), `missing owner suite: ${owner}/${suite}`)
})
