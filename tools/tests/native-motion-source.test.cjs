// This is Vue source/state/lifetime evidence, NOT native CSS timing or desktop pixels.
// BaseTransition avoids browser DOM hooks; the real compiler/reactivity/renderer still run.
const test = require('node:test')
const assert = require('node:assert/strict')
const fs = require('node:fs')
const path = require('node:path')
const vm = require('node:vm')
const Vue = require('../../ui/node_modules/vue')
const { parse, compileScript } = require('../../ui/node_modules/@vue/compiler-sfc')
const { motionSource } = require('../prepare-native-live.cjs')

const css = '.motion-box { padding:12px; }\n'
  + '.motion-enter-active,.motion-leave-active { transition:opacity 300ms ease,transform 300ms ease; }\n'
  + '.motion-enter-from,.motion-leave-to { opacity:0; transform:translateX(80px); }\n'
  + '.motion-enter-to,.motion-leave-from { opacity:1; transform:translateX(0); }'
const author = '<template><div class="motion-box">Original author</div></template>\n<style scoped>' + css + '</style>'

function mountSource(source) {
  const parsed = parse(source)
  assert.deepEqual(parsed.errors, [], 'generated motion SFC must parse')
  const script = compileScript(parsed.descriptor, { id: 'motion-source-behavior', inlineTemplate: true })
  const code = script.content.replace(/^import\s*\{([^}]+)\}\s*from\s*['"]vue['"];?/gm,
    (_, names) => 'const { ' + names.replace(/\bas\b/g, ':') + ' } = Vue')
    .replace('export default', 'module.exports =')
  const clock = { active: false, callback: null, delay: null, clears: 0 }
  const handle = {}
  const module = { exports: {} }
  vm.runInNewContext(code, {
    module,
    Vue: { ...Vue, Transition: { ...Vue.BaseTransition, props: { ...Vue.BaseTransition.props, name: String } } },
    setInterval(callback, delay) {
      assert.equal(clock.callback, null, 'one bounded author interval is sufficient')
      clock.callback = callback; clock.delay = delay; clock.active = true
      return handle
    },
    clearInterval(value) {
      assert.equal(value, handle)
      clock.active = false; clock.clears++
    },
  })
  const node = (type, text = '') => ({ type, text, parent: null, children: [], props: {} })
  const remove = child => {
    if (child.parent) child.parent.children.splice(child.parent.children.indexOf(child), 1)
    child.parent = null
  }
  const renderer = Vue.createRenderer({
    createElement: tag => node(tag), createText: text => node('#text', text), createComment: text => node('#comment', text),
    setText: (target, text) => { target.text = text },
    setElementText: (target, text) => { target.text = text; target.children = [] },
    patchProp: (target, name, previous, value) => { target.props[name] = value },
    insert(child, parent, anchor = null) {
      remove(child)
      const index = anchor ? parent.children.indexOf(anchor) : -1
      parent.children.splice(index < 0 ? parent.children.length : index, 0, child); child.parent = parent
    },
    remove, parentNode: target => target.parent,
    nextSibling: target => target.parent?.children[target.parent.children.indexOf(target) + 1] || null,
  })
  const root = node('#root'), warnings = []
  const app = renderer.createApp(module.exports)
  app.config.warnHandler = warning => { warnings.push(warning) }
  app.mount(root)
  const motionNodes = () => {
    const found = []
    const walk = target => {
      if (String(target.props.class || '').split(/\s+/).includes('motion-box')) found.push(target)
      target.children.forEach(walk)
    }
    walk(root)
    return found
  }
  return { clock, warnings, motionNodes, unmount: () => app.unmount(),
    async tick() { assert.equal(clock.active, true, 'interval has already stopped'); clock.callback(); await Vue.nextTick() } }
}

test('the generated interval actually removes and reinserts the authored motion node', async () => {
  const mounted = mountSource(motionSource(author))
  try {
    assert.equal(mounted.clock.delay, 1000)
    assert.equal(mounted.motionNodes()[0].text, 'Original author')
    await mounted.tick()
    assert.equal(mounted.motionNodes().length, 0, 'shown=false must remove the transition child, not just mutate unused state')
    await mounted.tick()
    assert.equal(mounted.motionNodes()[0].text, 'Original author')
    assert.deepEqual(mounted.warnings, [])
  } finally { mounted.unmount() }
})

test('the motion source stops its interval after exactly six state changes', async () => {
  const mounted = mountSource(motionSource(author))
  try {
    for (let index = 0; index < 6; index++) await mounted.tick()
    assert.equal(mounted.clock.active, false, 'six-episode probe must stop scheduling author work')
    assert.ok(mounted.clock.clears > 0)
    assert.equal(mounted.motionNodes().length, 1)
    assert.deepEqual(mounted.warnings, [])
  } finally { mounted.unmount() }
})

test('unmount cancels the author interval before the six changes finish', async () => {
  const mounted = mountSource(motionSource(author))
  await mounted.tick()
  mounted.unmount()
  assert.equal(mounted.clock.active, false)
  assert.ok(mounted.clock.clears > 0)
})

test('the real author fixture with a nested footer template yields an isolated working motion node', async () => {
  const original = fs.readFileSync(path.resolve(__dirname, '../../backend/tools/fixtures/native-live-acceptance.vue'), 'utf8')
  const originalCss = parse(original).descriptor.styles[0].content
  for (const slow of [false, true]) {
    const source = motionSource(original, slow)
    assert.ok(source.includes(originalCss), 'the exact authored stylesheet must survive extraction')
    const mounted = mountSource(source)
    try {
      assert.equal(mounted.motionNodes()[0].text, 'Animated card')
      await mounted.tick()
      assert.equal(mounted.motionNodes().length, 0)
      await mounted.tick()
      assert.equal(mounted.motionNodes()[0].text, 'Animated card')
      assert.deepEqual(mounted.warnings, [], 'unrelated author components and bindings must not leak into the probe')
    } finally { mounted.unmount() }
  }
})

for (const [name, source] of [
  ['missing motion root', author.replace('class="motion-box"', 'class="different"')],
  ['duplicate motion roots', author.replace('</template>', '<div class="motion-box">Duplicate</div></template>')],
  ['a different conditional binding', author.replace('<div class=', '<div v-if="another" class=')],
  ['v-pre masking the controlled conditional', author.replace('<div class=', '<div v-pre class=')],
  ['v-once caching the controlled root', author.replace('<div class=', '<div v-once class=')],
]) {
  test('motion extraction refuses ' + name, () => {
    assert.throws(() => motionSource(source), /motion.*(?:root|node|binding|shown)/i)
  })
}
