'use strict'
const assert = require('node:assert/strict')
const fs = require('node:fs')
const path = require('node:path')
const { spawnSync } = require('node:child_process')
const test = require('node:test')
const { testTempRoot } = require('../helpers/project-temp.cjs')

const ROOT = path.resolve(__dirname, '../../../..')
const testSource = fs.readFileSync(path.join(ROOT, 'packages/crabpad-sdk/templates/vue/native/cli.cjs'))

function project(t) {
  const parent = fs.realpathSync(testTempRoot(ROOT))
  const root = fs.mkdtempSync(path.join(parent, 'sdk-command-'))
  t.after(() => {
    assert.equal(path.dirname(fs.realpathSync(root)), parent)
    fs.rmSync(root, { recursive: true, force: true })
  })
  fs.mkdirSync(path.join(root, 'native'))
  fs.mkdirSync(path.join(root, 'tests'))
  fs.writeFileSync(path.join(root, 'native/cli.cjs'), testSource)
  for (const [from, to] of [
    ['packages/crabpad-sdk/project/scaffold-project.cjs', 'native/project/scaffold-project.cjs'],
    ['packages/crabpad-sdk/build/process-budget.cjs', 'native/build/process-budget.cjs'],
    ['packages/crabpad-sdk/build/build-pipeline.cjs', 'native/build/build-pipeline.cjs'],
    ['packages/crabpad-sdk/testing/test-runner.cjs', 'native/testing/test-runner.cjs'],
    ['packages/crabpad-sdk/testing/node-file-receipts.cjs', 'native/testing/node-file-receipts.cjs'],
    ['packages/crabpad-sdk/testing/node-test-gate.cjs', 'native/testing/node-test-gate.cjs'],
  ]) {
    fs.mkdirSync(path.dirname(path.join(root, to)), { recursive: true })
    fs.copyFileSync(path.join(ROOT, from), path.join(root, to))
  }
  return {
    root,
    write(file, source) { fs.writeFileSync(path.join(root, file), source) },
    run(mode) {
      const child = spawnSync(process.execPath, [path.join(root, 'native/cli.cjs'), mode], {
        cwd: parent, encoding: 'utf8', timeout: 30000, windowsHide: true,
        env: Object.fromEntries(Object.entries(process.env).filter(([key]) => !/^(?:NODE_OPTIONS|CRABPAD_TEST_TIMEOUT_MS)$/i.test(key))),
      })
      assert.ifError(child.error)
      return { code: child.status, output: child.stdout + child.stderr }
    },
  }
}

test('SDK test discovers project cases only and preserves named results', t => {
  const app = project(t)
  app.write('tests/editor.test.cjs', "const {test}=require('node:test'); test('opens document',()=>console.log('x'.repeat(40000))); test('saves document',()=>{})")
  app.write('outside.test.cjs', "throw Error('outside of project tests')")
  const result = app.run('test')
  assert.equal(result.code, 0, result.output)
  assert.match(result.output, /ok 1 - opens document/)
  assert.match(result.output, /ok 2 - saves document/)
  assert.match(result.output, /# tests 2/)
})

test('SDK package refuses failing, skipped, and missing tests before creating a build', t => {
  const app = project(t)
  for (const [content, reason] of [
    [null, /No test files.*tests/],
    ["require('node:test').skip('not implemented',()=>{})", /skipped|未完成/],
    ["require('node:test')('fails before build',()=>{throw Error('author test failure')})", /author test failure/],
  ]) {
    if (content !== null) app.write('tests/app.test.cjs', content)
    const result = app.run('package')
    assert.notEqual(result.code, 0, result.output)
    assert.match(result.output, reason)
    assert.doesNotMatch(result.output, /native.config.json|build: PASS/)
    assert.equal(fs.existsSync(path.join(app.root, 'target/build')), false)
    assert.equal(fs.existsSync(path.join(app.root, 'target/package')), false)
  }
})

test('formal verification and the repository runner discover the SDK tests', () => {
  const { discoverRepositoryTests } = require('../../../../packages/crabpad-sdk/crabpad/check/test.cjs')
  assert.ok(discoverRepositoryTests().includes('packages/crabpad-sdk/tests/scaffold/commands.test.cjs'))
  assert.ok(discoverRepositoryTests().some(file => file.startsWith('ui/tests/')))
})
