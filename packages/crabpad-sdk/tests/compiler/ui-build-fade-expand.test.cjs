const test = require('node:test')
const assert = require('node:assert/strict')
const fs = require('node:fs')
const path = require('node:path')
const { createNativeVuePlugin, NAIVE_ES_DIR } = require('../helpers/native-ui-compiler.cjs')

const root = path.resolve(__dirname, '../../../..')
const modulePath = path.join(NAIVE_ES_DIR, '_internal/fade-in-expand-transition/src/FadeInExpandTransition.mjs')
const original = fs.readFileSync(modulePath, 'utf8')
const imports = 'import { Transition, TransitionGroup, defineComponent, h } from "vue";'
const beforeLeave = `    function handleBeforeLeave(el) {
      if (props.width) el.style.maxWidth = \`\${el.offsetWidth}px\`;else el.style.maxHeight = \`\${el.offsetHeight}px\`;
      el.offsetWidth;
    }`
const leave = `    function handleLeave(el) {
      if (props.width) el.style.maxWidth = "0";else el.style.maxHeight = "0";
      el.offsetWidth;
      const {
        onLeave
      } = props;
      if (onLeave) onLeave();
    }`
const enter = `    function handleEnter(el) {
      el.style.transition = "none";
      if (props.width) {
        const memorizedWidth = el.offsetWidth;
        el.style.maxWidth = "0";
        el.offsetWidth;
        el.style.transition = "";
        el.style.maxWidth = \`\${memorizedWidth}px\`;
      } else if (props.reverse) {
        el.style.maxHeight = \`\${el.offsetHeight}px\`;
        el.offsetHeight;
        el.style.transition = "";
        el.style.maxHeight = "0";
      } else {
        const memorizedHeight = el.offsetHeight;
        el.style.maxHeight = "0";
        el.offsetWidth;
        el.style.transition = "";
        el.style.maxHeight = \`\${memorizedHeight}px\`;
      }
      el.offsetWidth;
    }`
const phases = ['    function handleAfterLeave(el) {', '    function handleAfterEnter(el) {']
const hooks = `        onEnter: handleEnter,`

function entries(readSource) {
  const result = []
  createNativeVuePlugin(readSource ? { readSource } : {}).setup({
    onResolve() {}, onLoad(options, callback) { result.push({ ...options, callback }) },
  })
  return result
}
function load(file, readSource) {
  const matches = entries(readSource).filter(entry => entry.filter.test(file))
  assert.equal(matches.length, 1, 'one narrowly matched fade native layout adapter')
  return matches[0].callback({ path: file })
}

test('fade native layout adapter preserves upstream source and component identity', () => {
  const result = load(modulePath)
  assert.equal(result.errors, undefined)
  assert.equal(result.loader, 'js')
  assert.equal(result.resolveDir, path.dirname(modulePath))
  assert.match(result.contents, /__observeNativeFrame/)
  assert.match(result.contents, /onBeforeUnmount/)
  assert.match(result.contents, /FadeInExpandTransition_default = defineComponent/)
  assert.equal(fs.readFileSync(modulePath, 'utf8'), original)
})

for (const [index, anchor] of [imports, beforeLeave, leave, enter, ...phases, hooks].entries()) {
  for (const duplicate of [false, true]) {
    test(`fade native layout refuses ${duplicate ? 'duplicate' : 'missing'} anchor ${index}`, () => {
      assert.equal(original.split(anchor).length, 2, 'negative control starts from exact installed source')
      const source = duplicate ? `${original}\n${anchor}` : original.replace(anchor, '')
      const result = load(modulePath, () => source)
      assert.equal(result.contents, undefined)
      assert.equal(result.errors?.length, 1)
      assert.match(result.errors[0].text, /native fade layout anchor mismatch/)
      assert.ok(result.errors[0].text.includes(modulePath))
    })
  }
}

test('fade native layout does not intercept author modules browser plugins or other transitions', () => {
  const match = entries().find(entry => entry.filter.test(modulePath))
  assert.ok(match)
  for (const file of [
    path.join(root, 'ui/src/FadeInExpandTransition.mjs'),
    path.join(NAIVE_ES_DIR, 'message/src/MessageEnvironment.mjs'),
    path.join(NAIVE_ES_DIR, '_internal/other/src/FadeInExpandTransition.mjs'),
  ]) assert.equal(match.filter.test(file), false)
})
