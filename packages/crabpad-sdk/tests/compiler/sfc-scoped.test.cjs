const test = require('node:test')
const assert = require('node:assert/strict')
const fs = require('node:fs')
const path = require('node:path')
const { loadSfcModule, loadSfcStyle } = require('../helpers/native-ui-compiler.cjs')
const source = '<template><div class="card">Hello</div></template><style scoped>.card { color: red }</style>'

test('SFC scoped styles share the exact scope ID between render and CSS', () => {
  const file = path.resolve('target/fixture/Child.vue')
  const module = loadSfcModule(file, source, { browserStyles: true })
  const style = loadSfcStyle(file, source, 0)
  assert.equal(style.errors, undefined, 'scoped CSS must be compiled, not rejected')
  const scope = /script\.__scopeId = "([^"]+)"/.exec(module.contents)?.[1]
  assert.ok(scope, 'component must carry the same compiled scope identity')
  assert.ok(style.contents.includes(`[${scope}]`), style.contents)
  assert.ok(!style.contents.includes('data-v-undefined'))
})

test('SFC template compiler enables scope attributes only for scoped components', () => {
  const plugin = fs.readFileSync(path.resolve(__dirname, '../../../..', 'packages/crabpad-sdk/build/ui-build-plugins.cjs'), 'utf8')
  assert.match(plugin, /scoped:\s*r\.descriptor\.styles\.some\(/)
})
