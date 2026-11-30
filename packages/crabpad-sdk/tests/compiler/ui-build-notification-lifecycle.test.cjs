const { testTempRoot } = require('../helpers/project-temp.cjs')
const test = require('node:test')
const assert = require('node:assert/strict')
const fs = require('node:fs')
const path = require('node:path')
const { nativeVuePlugin, NAIVE_ES_DIR } = require('../helpers/native-ui-compiler.cjs')

const root = path.resolve(__dirname, '../../../..')
const modulePath = path.join(NAIVE_ES_DIR, 'notification/src/NotificationEnvironment.mjs')
const original = fs.readFileSync(modulePath, 'utf8')
const imports = 'import { Transition, createBlock, defineComponent, inject, mergeProps, nextTick, onMounted, openBlock, ref } from "vue";'
const timer = '    let timerId = null;'
const beforeEnter = `    function handleBeforeEnter(el) {
      wipTransitionCountRef.value++;
      nextTick(() => {
        el.style.height = \`\${el.offsetHeight}px\`;
        el.style.maxHeight = "0";
        el.style.transition = "none";
        el.offsetHeight;
        el.style.transition = "";
        el.style.maxHeight = el.style.height;
      });
    }`
const leaveTarget = `      el.style.maxHeight = "0";
      el.offsetHeight;`
const closePromise = `      if (onClose) Promise.resolve(onClose()).then(feedback => {
        if (feedback === false) return;
        hide();
      });else hide();`
const phases = ['    function hide() {', '    function handleAfterEnter(el) {', '    function handleBeforeLeave(el) {', '    function handleAfterLeave() {']

function loaders() {
  const result = []
  nativeVuePlugin.setup({ onResolve() {}, onLoad(options, callback) { result.push({ ...options, callback }) } })
  return result
}
function loader(file) {
  const matches = loaders().filter(entry => entry.filter.test(file))
  assert.equal(matches.length, 1, 'one narrowly matched notification environment loader')
  return matches[0].callback
}

test('native notification cleanup patches only build input and preserves installed dependencies', () => {
  const result = loader(modulePath)({ path: modulePath })
  assert.equal(result.errors, undefined)
  assert.equal(result.loader, 'js')
  assert.match(result.contents, /onBeforeUnmount\(\(\) => \{[\s\S]*?window\.clearTimeout\(timerId\);[\s\S]*?timerId = null;/)
  assert.equal(fs.readFileSync(modulePath, 'utf8'), original)
})

for (const [name, source] of [
  ['missing import', original.replace(imports, imports.replace('onMounted, ', ''))],
  ['duplicate import', `${original}\n${imports}`],
  ['missing timer', original.replace(timer, '    let timerId;')],
  ['duplicate timer', `${original}\n${timer}`],
  ['missing measurement phase', original.replace(beforeEnter, '    function handleBeforeEnter() {}')],
  ['duplicate measurement phase', `${original}\n${beforeEnter}`],
  ['missing leave seed', original.replace(leaveTarget, '      el.style.maxHeight = "0";')],
  ['duplicate leave seed', `${original}\n${leaveTarget}`],
  ['missing close promise', original.replace(closePromise, '      if (onClose) onClose();')],
  ['duplicate close promise', `${original}\n${closePromise}`],
  ...phases.flatMap((phase, index) => [
    [`missing phase ${index}`, original.replace(phase, phase.replace('() {', ' () {').replace('(el) {', ' (el) {'))],
    [`duplicate phase ${index}`, `${original}\n${phase}`],
  ]),
]) {
  test(`native notification cleanup refuses ${name} anchors`, () => {
    const tmp = testTempRoot(root)
    fs.mkdirSync(tmp, { recursive: true })
    const directory = fs.mkdtempSync(path.join(tmp, 'notification-build-contract-'))
    const file = path.join(directory, 'node_modules/naive-ui/es/notification/src/NotificationEnvironment.mjs')
    fs.mkdirSync(path.dirname(file), { recursive: true })
    fs.writeFileSync(file, source, { flag: 'wx' })
    try {
      const result = loader(file)({ path: file })
      assert.equal(result.contents, undefined, 'cannot compile unpatched upgraded dependencies')
      assert.equal(result.errors?.length, 1)
      assert.match(result.errors[0].text, /native notification cleanup anchor mismatch/)
      assert.ok(result.errors[0].text.includes(file))
    } finally { fs.rmSync(directory, { recursive: true, force: true }) }
  })
}

test('native notification cleanup does not intercept providers or similarly named author modules', () => {
  const entry = loaders().find(entry => entry.filter.test(modulePath))
  for (const file of [
    path.join(NAIVE_ES_DIR, 'notification/src/NotificationProvider.mjs'),
    path.join(NAIVE_ES_DIR, 'message/src/MessageEnvironment.mjs'),
    path.join(root, 'ui/src/NotificationEnvironment.mjs'),
  ]) assert.equal(entry.filter.test(file), false, file)
})
