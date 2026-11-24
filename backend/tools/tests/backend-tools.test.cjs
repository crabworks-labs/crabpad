const test = require('node:test')
const assert = require('node:assert/strict')
const fs = require('node:fs')
const path = require('node:path')
const { spawnSync } = require('node:child_process')

const root = path.resolve(__dirname, '../../..')
const helpers = ['css-capabilities', 'framework-capabilities', 'generated-materials', 'license-materials',
  'license-supplement', 'scaffold-dev', 'scaffold-package', 'scaffold-project', 'scaffold-watch']

for (const name of helpers) {
  test(`root ${name} compatibility entry returns the canonical backend implementation`, () => {
    const canonical = require(path.join(root, 'backend/tools/lib', name + '.cjs'))
    assert.strictEqual(require(path.join(root, 'tools/lib', name + '.cjs')), canonical)
  })
}

test('scaffold creator uses backend implementations while preserving generated native paths', () => {
  const source = fs.readFileSync(path.join(root, 'backend/tools/create-scaffold.cjs'), 'utf8')
  for (const [from, to] of [
    ['backend/tools/lib/scaffold-project.cjs', 'native/cli.cjs'],
    ['backend/tools/lib/scaffold-package.cjs', 'native/scaffold-package.cjs'],
    ['backend/tools/lib/generated-materials.cjs', 'native/generated-materials.cjs'],
    ['backend/crates/crabpad-runtime/src/vline/native-naive.tbl', 'native/components.tbl'],
  ]) assert.ok(source.includes(`['${from}', '${to}']`), `${from} must be copied to ${to}`)
})

test('root PREPARE entry preserves canonical failure attribution and performs no capture', () => {
  const results = ['tools/capture-generated-components.cjs', 'backend/tools/capture-generated-components.cjs'].map(file =>
    spawnSync(process.execPath, [path.join(root, file)], { cwd: root, encoding: 'utf8', timeout: 30000 }))
  for (const result of results) {
    assert.ifError(result.error)
    assert.equal(result.status, 1)
    assert.match(result.stderr, /GENERATED_OUTPUT_REQUIRED/)
    assert.equal(result.stdout, '')
  }
  assert.equal(results[0].stderr, results[1].stderr)
})
