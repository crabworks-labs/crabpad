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
    ['backend/tools/vue-nativec/extract-naive.mjs', 'crabpad/tools/vue-nativec/extract-naive.mjs'],
    ['backend/tools/vue-nativec/radio-decoration.mjs', 'crabpad/tools/vue-nativec/radio-decoration.mjs'],
    ['backend/tools/vue-nativec/tbl.mjs', 'crabpad/tools/vue-nativec/tbl.mjs'],
  ]) {
    assert.ok(fs.existsSync(path.join(root, 'packages/crabpad-sdk', current)), current)
    assert.equal(fs.existsSync(path.join(root, old)), false, old)
  }
})
