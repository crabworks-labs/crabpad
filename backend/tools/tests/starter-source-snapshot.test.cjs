const { testTempRoot } = require('../../../tools/tests/helpers/project-temp.cjs')
const test = require('node:test')
const assert = require('node:assert/strict')
const fs = require('node:fs')
const path = require('node:path')
const { createVueSfcPlugin, loadSfcStyle, hash } = require('../../../tools/lib/ui-build-plugins.cjs')
const { devIdentity, createBuildSources } = require('../lib/scaffold-dev.cjs')
const compiler = require('../../../ui/node_modules/@vue/compiler-sfc')
const root = path.resolve(__dirname, '../../..')

test('source snapshot retains consumed bytes and refuses changed or unobserved inputs', () => {
  const directory = fs.mkdtempSync(path.join(testTempRoot(root), 'source-state-'))
  const file = path.join(directory, 'value.js')
  fs.writeFileSync(file, 'export default 1')
  const sources = createBuildSources()
  assert.equal(sources.read(file), 'export default 1')
  fs.writeFileSync(file, 'export default 2')
  assert.equal(sources.read(file), 'export default 1')
  assert.throws(() => sources.verify([file]), /changed during build/)
  assert.throws(() => sources.verify([path.join(directory, 'unobserved.js')]), /not captured/)
})

const first = '<script setup>const value="source-A"</script><template><p>{{ value }}</p></template><style>p{color:red}</style>'
const second = '<script setup>const value="source-B"</script><template><p>changed {{ value }}</p></template><style>p{color:blue}</style>'

test('all SFC virtual modules consume the same build source snapshot', () => {
  const directory = fs.mkdtempSync(path.join(testTempRoot(root), 'build-source-'))
  const file = path.join(directory, 'Page.vue')
  fs.writeFileSync(file, first)
  const source = new Map([[file, fs.readFileSync(file, 'utf8')]])
  const readSource = file => source.get(file)
  const loads = []
  createVueSfcPlugin({ readSource }).setup({ onStart() {}, onResolve() {}, onLoad(options, load) { loads.push({ ...options, load }) } })
  loads.find(entry => !entry.namespace).load({ path: file })
  fs.writeFileSync(file, second)
  const script = loads.find(entry => entry.namespace === 'vue-script').load({ path: `${file}?vue&type=script` })
  assert.ok(script.contents.includes('source-A'), 'script must not reread source B after the component module read A')
  assert.ok(!script.contents.includes('source-B'))
  const template = loads.find(entry => entry.namespace === 'vue-template').load({ path: `${file}?vue&type=template` })
  assert.ok(!template.contents.includes('changed'))
  assert.ok(loadSfcStyle(file, readSource(file), 0).contents.includes('red'))
})

test('dev identity uses the bundle source snapshot, not later live file contents', () => {
  const directory = fs.mkdtempSync(path.join(testTempRoot(root), 'identity-source-'))
  const file = path.join(directory, 'Page.vue')
  fs.writeFileSync(file, first)
  const before = devIdentity([file], directory, compiler, hash)
  fs.writeFileSync(file, second)
  const snapshot = devIdentity([file], directory, compiler, hash, () => first)
  assert.equal(snapshot.scriptHash, before.scriptHash, 'the bundle and script identity must both describe source A')
  assert.equal(snapshot.templatesHash, before.templatesHash)
})
