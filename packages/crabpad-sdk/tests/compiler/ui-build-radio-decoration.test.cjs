const test = require('node:test')
const assert = require('node:assert/strict')
const fs = require('node:fs')
const path = require('node:path')
const { pathToFileURL } = require('node:url')
const { createNativeVuePlugin, NAIVE_ES_DIR } = require('../helpers/native-ui-compiler.cjs')

const modulePath = path.join(NAIVE_ES_DIR, 'radio/src/Radio.mjs')
const original = fs.readFileSync(modulePath, 'utf8')
const anchor = `      }, null, 2), createElementVNode("input", {`
function loaders() {
  const entries = []
  createNativeVuePlugin({ readSource: () => original }).setup({
    onResolve() {}, onLoad(options, callback) { entries.push({ ...options, callback }) },
  })
  return entries
}
function load(source = original) {
  const entries = []
  createNativeVuePlugin({ readSource: () => source }).setup({
    onResolve() {}, onLoad(options, callback) { entries.push({ ...options, callback }) },
  })
  const matching = entries.filter(entry => entry.filter.test(modulePath))
  assert.equal(matching.length, 1, 'one narrowly matched upstream radio adapter')
  return matching[0].callback({ path: modulePath })
}

test('native radio keeps its original component and materializes only the before decoration', () => {
  const result = load()
  assert.equal(result.errors, undefined)
  assert.match(result.contents, /Radio_default = defineComponent/)
  assert.match(result.contents, /n-radio|mergedClsPrefix/)
  assert.match(result.contents, /radio__dot-inner/)
  assert.match(result.contents, /"aria-hidden": "true"/)
  assert.match(result.contents, /onChange: this\.handleRadioInputChange/)
  assert.equal(fs.readFileSync(modulePath, 'utf8'), original, 'installed upstream source stays unchanged')
})
for (const duplicate of [false, true]) {
  test(`native radio refuses ${duplicate ? 'duplicate' : 'missing'} decoration anchor`, () => {
    assert.equal(original.split(anchor).length, 2)
    const result = load(duplicate ? original + '\n' + anchor : original.replace(anchor, ''))
    assert.equal(result.contents, undefined)
    assert.equal(result.errors?.length, 1)
    assert.match(result.errors[0].text, /native radio decoration anchor mismatch/)
  })
}
test('native radio adapter never intercepts radio-button, group, or author modules', () => {
  const entry = loaders().find(entry => entry.filter.test(modulePath))
  assert.ok(entry)
  for (const file of [
    path.join(NAIVE_ES_DIR, 'radio/src/RadioGroup.mjs'),
    path.join(NAIVE_ES_DIR, 'radio/src/RadioButton.mjs'),
    path.join(__dirname, '../../../../ui/src/Radio.mjs'),
  ]) assert.equal(entry.filter.test(file), false)
})

test('radio pseudo decoration rules become a real descendant using the exact upstream declarations', async () => {
  const { lowerRadioDecoration } = await import('../../crabpad/tools/vue-nativec/radio-decoration.mjs')
  const cssr = await import(pathToFileURL(path.join(NAIVE_ES_DIR, 'radio/src/styles/radio.cssr.mjs')).href)
  const chunks = []
  cssr.default.mount({ id: 'test-radio-decoration', props: {}, ssr: {
    adapter(_id, css) { chunks.push(String(css)) }, context: { ids: new Set(), styles: [] },
  } })
  const css = chunks.join('\n')
  const result = lowerRadioDecoration('radio', css)
  assert.equal(result.count, 3)
  assert.match(result.css, /\.n-radio__dot > \.n-radio__dot-inner/)
  assert.match(result.css, /\.n-radio__dot--checked > \.n-radio__dot-inner/)
  assert.match(result.css, /\.n-radio--disabled[^{}]+\.n-radio__dot > \.n-radio__dot-inner/)
  assert.match(result.css, /left:\s*4px;\s*top:\s*4px;/)
  assert.match(result.css, /background:\s*var\(--n-dot-color-active\)/)
  assert.match(result.css, /border-radius:\s*50%/)
  assert.match(result.css, /width:\s*calc\(100% - 8px\)/)
  assert.doesNotMatch(result.css, /\.n-radio__dot(?:::before|\.n-radio__dot--checked::before)/)
  assert.deepEqual(lowerRadioDecoration('checkbox', css), { css, count: 0 })
  for (const bad of [css.replace('.n-radio__dot::before', '.changed::before'), css + '\n.n-radio__dot::before {}']) {
    assert.throws(() => lowerRadioDecoration('radio', bad), /radio decoration style anchor mismatch/)
  }
})
