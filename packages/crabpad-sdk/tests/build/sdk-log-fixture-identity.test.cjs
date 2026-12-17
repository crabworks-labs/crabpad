'use strict'
const { test, before, after } = require('node:test')
const assert = require('node:assert/strict')
const fs = require('node:fs')
const path = require('node:path')
const { sourceIdentity, INPUTS } = require('../../sdk-artifact.cjs')

let directory, base
const helper = 'packages/crabpad-sdk/tests/crabpad/helpers/log-view-bundle.cjs'
const added = new Set(['crabpad.js', 'ui/package.json', 'ui/native', 'ui/src', helper])
const legacyInputs = INPUTS.filter(input => !added.has(input))
before(() => {
  assert.ok(process.env.CRABPAD_TEST_TMP, 'Test fixtures must use selected target/tmp')
  directory = fs.mkdtempSync(path.join(process.env.CRABPAD_TEST_TMP, 'sdk-log-identity-'))
  base = path.join(directory, 'base')
  for (const input of INPUTS) {
    const target = path.join(base, input)
    if (path.extname(input)) {
      fs.mkdirSync(path.dirname(target), { recursive: true })
      fs.writeFileSync(target, 'fixture\n')
    } else fs.mkdirSync(target, { recursive: true })
  }
  for (const input of ['ui/src/components/LogViewer.vue', 'ui/native/components/editor-shim.js', helper]) {
    fs.mkdirSync(path.dirname(path.join(base, input)), { recursive: true })
    fs.writeFileSync(path.join(base, input), 'original\n')
  }
})
after(() => fs.rmSync(directory, { recursive: true, force: true }))

for (const input of ['ui/src/components/LogViewer.vue', 'ui/native/components/editor-shim.js', helper]) {
  test(`SDK identity covers real log fixture input ${input}`, () => {
    const root = fs.mkdtempSync(path.join(directory, 'private-'))
    fs.cpSync(base, root, { recursive: true })
    const before = sourceIdentity(root), legacyBefore = sourceIdentity(root, legacyInputs)
    fs.appendFileSync(path.join(root, input), 'changed\n')
    assert.equal(sourceIdentity(root, legacyInputs), legacyBefore, 'Negative control must expose the previously omitted input')
    assert.notEqual(sourceIdentity(root), before, 'Current identity must invalidate a receipt after the fixture source changes')
  })
}
