const test = require('node:test')
const assert = require('node:assert/strict')
const fs = require('node:fs')
const path = require('node:path')
const vm = require('node:vm')

const root = path.resolve(__dirname, '../../../..')
function context() {
  const elements = new Map(), handlers = new Map(), visible = []
  const document = {
    title: '',
    documentElement: { dataset: {}, appendChild(el) { visible.push(el); if (el.id) elements.set(el.id, el) } },
    getElementById(id) { return elements.get(id) || (id === 'app' ? { innerHTML: '<div>fixture</div>' } : null) },
    createElement() { return { style: {} } },
  }
  const ctx = vm.createContext({ document, window: { addEventListener(type, listener) { handlers.set(type, listener) } } })
  const builder = fs.readFileSync(path.join(root, 'packages/crabpad-sdk/crabpad/reference/build-webref.cjs'), 'utf8')
  const literal = /const HTML = (`[\s\S]*?`)\r?\n/.exec(builder)?.[1]
  assert.ok(literal, 'the real page template must exist')
  const html = vm.runInContext(literal, ctx)
  const script = /<script>([\s\S]*?)<\/script>/.exec(html)?.[1]
  assert.ok(script, 'the real page must install diagnostics before loading its bundle')
  vm.runInContext(script, ctx)
  return { ctx, document, handlers, visible }
}
function harness(c) {
  const source = fs.readFileSync(path.join(root, 'packages/crabpad-sdk/crabpad/reference/webref/entries/harness.js'), 'utf8')
  const start = source.indexOf('function stage(')
  const end = source.indexOf('/** 场景 mount props', start)
  assert.ok(start >= 0 && end > start)
  vm.runInContext(source.slice(start, end).replace('export async function', 'async function'), c.ctx)
}

test('browser page retains every load/runtime/rejection error even after subsequent work', () => {
  const c = context()
  c.handlers.get('error')({ message: 'load failed', error: new Error('load failed') })
  c.handlers.get('unhandledrejection')({ reason: new Error('later rejection') })
  assert.ok(Array.isArray(c.ctx.window.__webrefErrors), 'a durable error ledger is required')
  assert.equal(c.ctx.window.__webrefErrors.length, 2)
  assert.match(c.ctx.window.__webrefErrors[0], /load failed/)
  assert.match(c.ctx.window.__webrefErrors[1], /later rejection/)
})

test('Vue render failure cannot be overwritten by S4 or issue a ready title', async () => {
  const c = context()
  Object.assign(c.ctx, {
    COMPONENTS: { fileicon: {} }, reactive: value => value,
    sceneProps: () => ({}), h: () => null, NoopTransition: {},
    createPinia: () => ({}), nextTick: async () => {},
    createApp: () => {
      const app = { config: {}, component() {}, use() {}, mount() { app.config.errorHandler(new Error('render exploded'), null, 'render') } }
      return app
    },
  })
  harness(c)
  await vm.runInContext("runScene('fileicon', 0)", c.ctx)
  assert.notEqual(c.document.title, 'webref fileicon#0', 'a failed scene must not publish the ready title')
  assert.ok(c.ctx.window.__webrefErrors.some(error => error.includes('render exploded')))
  assert.match(c.document.getElementById('__webref_stage').textContent, /render exploded/)
})

test('about browser scene uses the product dark provider and replays release before memTick', async () => {
  const c = context(), provider = {}, about = {}, vnodes = []
  let releaseClicks = 0
  const release = { textContent: '释放内存', click() { releaseClicks++; c.ctx.memState.releaseBusy = true } }
  c.document.querySelectorAll = selector => selector === 'button' ? [release] : []
  Object.assign(c.ctx, {
    COMPONENTS: { about }, NaiveConfigProvider: provider, appDarkTheme: { name: 'dark' },
    reactive: value => value, sceneProps: () => ({}), NoopTransition: {},
    h: (component, props, slots) => { const node = { component, props, slots }; vnodes.push(node); return node },
    memState: { current: null, releaseBusy: false }, memSnapshot: (...values) => values,
    createPinia: () => ({}), nextTick: async () => {},
    createApp: Root => ({ config: {}, component() {}, use() {}, mount() { Root.render() } }),
  })
  harness(c)
  await vm.runInContext("runScene('about', 2)", c.ctx)
  assert.equal(vnodes.some(node => node.component === provider && node.props.theme === c.ctx.appDarkTheme), true, 'same dark provider as product/native scene')
  assert.equal(releaseClicks, 1, 'frame1 action must happen before frame2 snapshot')
  assert.equal(c.ctx.memState.releaseBusy, true)
  assert.equal(c.document.title, 'webref about#2')
})

test('successful browser scene retains the existing ready title with an empty error ledger', async () => {
  const c = context()
  Object.assign(c.ctx, {
    COMPONENTS: { fileicon: {} }, reactive: value => value,
    sceneProps: () => ({}), h: () => null, NoopTransition: {},
    createPinia: () => ({}), nextTick: async () => {},
    createApp: () => ({ config: {}, component() {}, use() {}, mount() {} }),
  })
  harness(c)
  await vm.runInContext("runScene('fileicon', 0)", c.ctx)
  assert.equal(c.document.title, 'webref fileicon#0')
  assert.deepEqual(Array.from(c.ctx.window.__webrefErrors || []), [])
  assert.equal(c.document.getElementById('__webref_stage'), null, 'normal diagnostic text must not contaminate visual parity pixels')
  assert.match(c.ctx.window.__webrefStage, /^S4 fileicon#0 /)
})
