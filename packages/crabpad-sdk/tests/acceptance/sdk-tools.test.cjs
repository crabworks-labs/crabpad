const test = require('node:test')
const assert = require('node:assert/strict')
const fs = require('node:fs')
const path = require('node:path')
const { spawnSync } = require('node:child_process')

const root = require('../helpers/repository-root.cjs')
test('shared SDK and CrabPad tools replace their old implementation locations', () => {
  for (const [old, shared] of [
    ['packages/crabpad-sdk/crabpad/lib/ui-build-plugins.cjs', 'build/ui-build-plugins.cjs'],
    ['packages/crabpad-sdk/crabpad/check/node-test-gate.cjs', 'testing/node-test-gate.cjs'],
    ['backend/tools/create-scaffold.cjs', 'export/create-scaffold.cjs'],
    ['backend/packages/crabpad-sdk/crabpad/lib/scaffold-project.cjs', 'project/scaffold-project.cjs'],
    ['backend/packages/crabpad-sdk/crabpad/lib/scaffold-package.cjs', 'project/scaffold-package.cjs'],
    ['backend/packages/crabpad-sdk/crabpad/lib/generated-materials.cjs', 'licenses/generated-materials.cjs'],
    ['ui/native/components/starter-runtime.js', 'vue-native/runtime/starter-runtime.js'],
  ]) {
    assert.ok(fs.existsSync(path.join(root, 'packages/crabpad-sdk', shared)), shared)
    assert.equal(fs.existsSync(path.join(root, old)), false, old)
  }
  for (const [old, current] of [
    ['backend/tools/asr/model_parts.py', 'crabpad/tools/asr/model_parts.py'],
    ['backend/tools/generate/gen-icon.py', 'crabpad/tools/generate/gen-icon.py'],
    ['backend/tools/generate/port-fns.py', 'crabpad/tools/generate/port-fns.py'],
    ['backend/tools/check-coverage-tools.py', 'crabpad/tools/check/check-coverage-tools.py'],
    ['backend/tools/capture-generated-components.cjs', 'crabpad/tools/materials/capture-generated-components.cjs'],
    ['backend/tools/check-generated-modules.cjs', 'crabpad/tools/materials/check-generated-modules.cjs'],
    ['backend/tools/collect-generated-components.cjs', 'crabpad/tools/materials/collect-generated-components.cjs'],
    ['backend/tools/trace-generated-modules.cjs', 'crabpad/tools/materials/trace-generated-modules.cjs'],
    ['backend/tools/vue-nativec/extract-naive.mjs', 'crabpad/tools/vue-nativec/extract-naive.mjs'],
    ['backend/tools/vue-nativec/radio-decoration.mjs', 'crabpad/tools/vue-nativec/radio-decoration.mjs'],
    ['backend/tools/vue-nativec/tbl.mjs', 'crabpad/tools/vue-nativec/tbl.mjs'],
  ]) {
    assert.ok(fs.existsSync(path.join(root, 'packages/crabpad-sdk', current)), current)
    assert.equal(fs.existsSync(path.join(root, old)), false, old)
  }
})

test('SDK PREPARE entry rejects a missing output without starting a capture', () => {
  const entry = path.join(root, 'packages/crabpad-sdk/crabpad/tools/materials/capture-generated-components.cjs')
  const result = spawnSync(process.execPath, [entry], { cwd: root, encoding: 'utf8', timeout: 30000 })
  assert.ifError(result.error)
  assert.equal(result.status, 1)
  assert.match(result.stderr, /GENERATED_OUTPUT_REQUIRED/)
  assert.equal(result.stdout, '')
})
