const test = require('node:test')
const assert = require('node:assert/strict')
const fs = require('node:fs')
const path = require('node:path')
const { createNativeVuePlugin, NAIVE_ES_DIR } = require('../helpers/native-ui-compiler.cjs')

const root = path.resolve(__dirname, '../../../..')
const modulePath = path.join(NAIVE_ES_DIR, 'message/src/MessageProvider.mjs')
const original = fs.readFileSync(modulePath, 'utf8')
const anchor = `        ref: inst => {
          if (inst) this.messageRefs[message.key] = inst;
        },`
function load(file, source = original) {
  const entries = []
  createNativeVuePlugin({ readSource: () => source }).setup({
    onResolve() {}, onLoad(options, callback) { entries.push({ ...options, callback }) },
  })
  const matches = entries.filter(entry => entry.filter.test(file))
  assert.equal(matches.length, 1, 'one narrowly matched native message reference cleanup')
  return matches[0].callback({ path: file })
}

test('message provider releases null references without replacing the original component', () => {
  const result = load(modulePath)
  assert.equal(result.errors, undefined)
  assert.equal(result.loader, 'js')
  assert.equal(result.resolveDir, path.dirname(modulePath))
  assert.match(result.contents, /else delete this\.messageRefs\[message\.key\]/)
  assert.match(result.contents, /MessageProvider_default = defineComponent/)
  assert.equal(fs.readFileSync(modulePath, 'utf8'), original)
})

for (const duplicate of [false, true]) {
  test(`message provider refuses ${duplicate ? 'duplicate' : 'missing'} reference anchor`, () => {
    assert.equal(original.split(anchor).length, 2)
    const source = duplicate ? `${original}\n${anchor}` : original.replace(anchor, '')
    const result = load(modulePath, source)
    assert.equal(result.contents, undefined)
    assert.equal(result.errors?.length, 1)
    assert.match(result.errors[0].text, /native message reference anchor mismatch/)
    assert.ok(result.errors[0].text.includes(modulePath))
  })
}

test('message reference cleanup does not intercept similarly named author or notification providers', () => {
  const entries = []
  createNativeVuePlugin().setup({ onResolve() {}, onLoad(options) { entries.push(options) } })
  const provider = entries.find(entry => entry.filter.test(modulePath))
  assert.ok(provider)
  for (const file of [
    path.join(root, 'ui/src/MessageProvider.mjs'),
    path.join(NAIVE_ES_DIR, 'notification/src/NotificationProvider.mjs'),
    path.join(NAIVE_ES_DIR, 'message/src/MessageEnvironment.mjs'),
  ]) assert.equal(provider.filter.test(file), false)
})
