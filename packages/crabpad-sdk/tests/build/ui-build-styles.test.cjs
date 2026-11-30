const { testTempRoot } = require('../../../../packages/crabpad-sdk/tests/helpers/project-temp.cjs')
const assert = require('node:assert/strict')
const test = require('node:test')
const fs = require('node:fs')
const path = require('node:path')
const { spawnSync } = require('node:child_process')
const { cargoTestTarget, selectedTarget } = require('../../../../packages/crabpad-sdk/tests/helpers/cargo-target.cjs')
const esbuild = require(path.join(__dirname, '../../../../ui/node_modules/esbuild'))
const plugins = require('../../../../packages/crabpad-sdk/tests/helpers/native-ui-compiler.cjs')
const ROOT = path.resolve(__dirname, '../../../..')

// 真 Rust 消费器 + 盘上的实际生成表；不是复写一份 JS 匹配器，也不恢复接受空 compound。
function consumeNaiveFollowerTable(table) {
  const target = cargoTestTarget('runtime')
  const compile = spawnSync('cargo', ['build', '--offline', '--locked', '--release', '-p', 'crabpad-runtime', '--example', 'naive-follower'], {
    cwd: ROOT, encoding: 'utf8', timeout: 600000,
    env: { ...process.env, CARGO_TARGET_DIR: target, TEMP: testTempRoot(ROOT), TMP: testTempRoot(ROOT) },
  })
  assert.ifError(compile.error)
  assert.equal(compile.status, 0, `Rust 消费探针必须先能编译：${compile.stdout || ''}${compile.stderr || ''}`)
  const exe = path.join(target, 'release/examples', process.platform === 'win32' ? 'naive-follower.exe' : 'naive-follower')
  return spawnSync(exe, [table], { cwd: ROOT, encoding: 'utf8' })
}

test('naive follower GLUE: actual generated table restores child pointer-events through Rust consumer', (t) => {
  const result = consumeNaiveFollowerTable(path.join(ROOT, 'backend/crates/crabpad-runtime/src/vline/native-naive.tbl'))
  assert.ifError(result.error)
  t.diagnostic(`${result.stdout || ''}${result.stderr || ''}`.trim())
  assert.equal(result.status, 0, `${result.stdout || ''}${result.stderr || ''}`)
  assert.match(result.stdout, /naive-follower: PASS actual table/)
})

test('naive table encoder: explicit universal selector contributes zero specificity', async () => {
  const { ruleFields } = await import('../../crabpad/tools/vue-nativec/tbl.mjs')
  const compound = (tag, classes = [], combinator = '') => ({ tag, classes, combinator, id: '', pseudos: [], pseudoElements: [], attrs: [] })
  assert.deepEqual(ruleFields({ chain: [compound('*')], decls: [{ prop: 'padding', value: '0' }] }), [0, ',*,,,,,', 'padding', '0'])
  assert.deepEqual(ruleFields({ chain: [compound('', ['foo']), compound('*', [], '>')], decls: [{ prop: 'pointer-events', value: 'all' }] }), [1000, ',,,foo,,,|c,*,,,,,', 'pointer-events', 'all'])
})

test('naive extractor: present Rust CSS parser and explicit output root regenerate the follower contract', t => {
  const dir = fs.mkdtempSync(path.join(testTempRoot(ROOT), 'naive-extract-contract-'))
  const scratchBase = testTempRoot(ROOT)
  const existingScratch = new Set(fs.readdirSync(scratchBase).filter(name => name.startsWith('naive-css-')))
  t.after(() => {
    for (const name of fs.readdirSync(scratchBase).filter(name => name.startsWith('naive-css-') && !existingScratch.has(name))) {
      fs.rmSync(path.join(scratchBase, name), { recursive: true, force: true })
    }
  })
  const target = selectedTarget()
  const result = spawnSync(process.execPath, [path.join(ROOT, 'packages/crabpad-sdk/crabpad/tools/vue-nativec/extract-naive.mjs'), ROOT,
    '--out-root', dir, '--tools', path.join(target, 'release/crabpad-tools.exe')], {
    cwd: ROOT, encoding: 'utf8', env: { ...process.env, CARGO_TARGET_DIR: target, TEMP: scratchBase, TMP: scratchBase, CRABPAD_TEST_TMP: scratchBase },
    timeout: 120000,
  })
  assert.ifError(result.error)
  assert.equal(result.status, 0, `${result.stdout || ''}${result.stderr || ''}`)
  const createdScratch = fs.readdirSync(scratchBase).filter(name => name.startsWith('naive-css-') && !existingScratch.has(name))
  assert.equal(createdScratch.length, 1, 'extractor creates exactly one Rust CSS scratch directory')
  const scratchDir = path.join(scratchBase, createdScratch[0])
  assert.equal(path.dirname(scratchDir), scratchBase, 'Rust CSS intermediate files stay under selected target/tmp')
  for (const file of ['parsed-styles.json', 'rust-styles.log']) assert.ok(fs.statSync(path.join(scratchDir, file)).isFile(), file + ' stays in the selected target scratch')
  const table = fs.readFileSync(path.join(dir, 'crates/crabpad-runtime/src/vline/native-naive.tbl'), 'utf8')
  const rows = table.split(/\r?\n/).filter((line) => line && !line.startsWith('#'))
  assert.ok(rows.length > 800, `真实组件表不可退化成只剩 GLUE：${rows.length}`)
  assert.ok(rows.includes('2000\t,,,v-binder-follower-container,,,|,,,v-binder-follower-content,,,|c,*,,,,,\tpointer-events\tall'))
  assert.ok(!rows.some((line) => line.includes('|c,,,,,,\tpointer-events\tall')), '旧空通配段不可回来')
  const report = JSON.parse(fs.readFileSync(path.join(dir, 'target/native-naive.json'), 'utf8'))
  assert.equal(report.components.length, 33)
  assert.ok(report.components.some(component => component.name === 'radio-group' && component.kept > 0), 'radio-group styles come from the installed upstream module')
  assert.ok(report.components.some(component => component.name === 'radio' && component.nativeDecorations === 3), 'only the exact three radio before decoration rules are lowered')
  assert.ok(report.components.some(component => component.name === 'modal' && component.kept > 0), 'modal styles must be present for the overlay family')
  assert.ok(report.components.some(component => component.name === 'slider' && component.kept > 0), 'slider styles must be present for the input family')
  assert.ok(rows.some(row => row.includes(',,,n-radio__dot,,,|c,,,n-radio__dot-inner,,,') && row.includes('\twidth\tcalc(100% - 8px)')), 'native inner dot keeps upstream size math')
  assert.ok(rows.some(row => row.includes(',,,n-radio__dot n-radio__dot--checked,,,|c,,,n-radio__dot-inner,,,') && row.includes('\topacity\t1')), 'native inner dot follows the upstream checked state')
  assert.ok(report.components.some(component => component.name === 'message' && component.kept > 0), 'message styles must be present, not silently skipped')
  assert.ok(report.components.some(component => component.name === 'notification' && component.kept > 0), 'notification styles must be present, not an export-only component')
  assert.ok(rows.some(row => row.includes(',,,n-notification-wrapper notification-transition-leave-active,,,') && row.includes('\ttransition\t')), 'real notification leave timing must reach the table')
  assert.ok(rows.some(row => row.includes(',,,n-notification,,,') && row.includes('\tbackground-color\tvar(--n-color)')), 'notification background comes from the real theme')
  assert.ok(rows.some(row => row.includes(',,,n-message-container n-message-container--top-right,,,') && row.includes('\talign-items\tflex-end')), 'real top-right positioning must reach the table')
  assert.ok(rows.some(row => row.includes(',,,n-message,,,') && row.includes('\tbackground-color\tvar(--n-color)')), 'message background comes from the real theme')
  const styleRows = rows.filter(row => !row.startsWith('@'))
  const definitions = rows.filter(row => row.startsWith('@keyframes\t')).map(row => row.split('\t')[1])
  assert.equal(report.tableRules, styleRows.length, 'selector rows and keyframe records have separate totals')
  assert.equal(report.keyframeDefinitions, definitions.length)
  assert.deepEqual(definitions, ['button-wave-spread', 'button-wave-opacity', 'spin-rotate', 'rotator'])
  for (const name of definitions) {
    assert.ok(rows.some(row => row.startsWith(`@${name}\t0\t`)), `${name}: missing initial keyframe`)
    assert.ok(rows.some(row => row.startsWith(`@${name}\t10000\t`)), `${name}: missing final keyframe`)
  }
  const unknown = new Map(report.unknownProps)
  for (const [property] of report.props.filter(([property]) => property === 'animation' || property.startsWith('animation-'))) {
    assert.equal(unknown.has(property), false, `Rust's delegated timing parser recognises ${property}`)
  }
})

test('naive extractor: global preflight comes from the installed upstream style module', () => {
  const dir = fs.mkdtempSync(path.join(testTempRoot(ROOT), 'naive-global-contract-'))
  const target = selectedTarget()
  const scratchBase = testTempRoot(ROOT)
  const result = spawnSync(process.execPath, [path.join(ROOT, 'packages/crabpad-sdk/crabpad/tools/vue-nativec/extract-naive.mjs'), ROOT,
    '--out-root', dir, '--tools', path.join(target, 'release/crabpad-tools.exe')], {
    cwd: ROOT, encoding: 'utf8', env: { ...process.env, CARGO_TARGET_DIR: target, TEMP: scratchBase, TMP: scratchBase, CRABPAD_TEST_TMP: scratchBase }, timeout: 120000,
  })
  assert.ifError(result.error)
  assert.equal(result.status, 0, `${result.stdout || ''}${result.stderr || ''}`)
  const report = JSON.parse(fs.readFileSync(path.join(dir, 'target/native-naive.json'), 'utf8'))
  assert.ok(report.components.some(component => component.name === 'global' && component.kept > 0), 'n-global is mounted by every themed component, not only n-* descendants')
  const table = fs.readFileSync(path.join(dir, 'crates/crabpad-runtime/src/vline/native-naive.tbl'), 'utf8')
  assert.match(table, /\t,body,,,,,\t[^\n]*line-height\t1\.6(?:\t|\n)/)
  assert.match(table, /\t,body,,,,,\|d,input,,,,,\t[^\n]*font-size\tinherit(?:\t|\n)/)
})

test('naive extractor: required style modules cannot silently disappear from the generated table', () => {
  for (const invalidExport of [false, true]) {
    const dir = fs.mkdtempSync(path.join(testTempRoot(ROOT), 'naive-missing-contract-'))
    const naive = path.join(dir, 'source'), output = path.join(dir, 'output')
    fs.mkdirSync(path.join(naive, 'es/_styles/global'), { recursive: true })
    fs.writeFileSync(path.join(naive, 'package.json'), '{"version":"test-fixture"}')
    if (invalidExport) fs.writeFileSync(path.join(naive, 'es/_styles/global/index.cssr.mjs'), 'export default {}')
    const target = selectedTarget()
    const result = spawnSync(process.execPath, [path.join(ROOT, 'packages/crabpad-sdk/crabpad/tools/vue-nativec/extract-naive.mjs'), ROOT,
      '--out-root', output, '--tools', path.join(target, 'release/crabpad-tools.exe')], {
      cwd: ROOT, encoding: 'utf8', env: { ...process.env, CARGO_TARGET_DIR: target, CRABPAD_NAIVE_ROOT: naive, TEMP: testTempRoot(ROOT), TMP: testTempRoot(ROOT), CRABPAD_TEST_TMP: testTempRoot(ROOT) }, timeout: 120000,
    })
    assert.ifError(result.error)
    assert.notEqual(result.status, 0, `${invalidExport ? 'invalid export' : 'missing module'}: cannot publish a GLUE-only success`)
    assert.match(`${result.stdout || ''}${result.stderr || ''}`, /global.*(?:缺失|不存在|css-render)|(?:缺失|不存在|css-render).*global/)
    assert.equal(fs.existsSync(path.join(output, 'crates/crabpad-runtime/src/vline/native-naive.tbl')), false)
  }
})

test('SFC style channel is opt-in; native glue stays free of browser CSS imports', () => {
  assert.equal(typeof plugins.loadSfcModule, 'function', 'shared loader must expose testable real SFC glue')
  const file = path.join(ROOT, 'target', 'not-written', 'Boxes.vue')
  const source = '<script setup>const n=1</script><template><div /></template><style>.first{padding:3px}</style><style>.second{margin:7px}</style>'
  const native = plugins.loadSfcModule(file, source)
  const browser = plugins.loadSfcModule(file, source, { browserStyles: true })
  assert.equal(native.errors, undefined)
  assert.doesNotMatch(native.contents, /type=style/)
  assert.ok(browser.contents.indexOf('type=style&index=0') < browser.contents.indexOf('type=style&index=1'))
  assert.match(browser.contents, /type=style&index=0/)
  assert.match(browser.contents, /type=style&index=1/)
})

test('SFC CSS extraction preserves raw block order and rejects unsupported styles, not silently omits them', () => {
  assert.equal(typeof plugins.loadSfcStyle, 'function')
  const file = path.join(ROOT, 'target', 'not-written', 'Boxes.vue')
  const source = '<template><div /></template><style>.a{padding:3px}</style><style>.b{padding:9px}</style>'
  assert.equal(plugins.loadSfcStyle(file, source, 0).contents, '.a{padding:3px}')
  assert.equal(plugins.loadSfcStyle(file, source, 1).contents, '.b{padding:9px}')
  assert.ok(plugins.loadSfcStyle(file, source, 2).errors.length)
  const scopedSource = '<template><div /></template><style scoped>.a{padding:1px}</style>'
  const scoped = plugins.loadSfcStyle(file, scopedSource, 0)
  const module = plugins.loadSfcModule(file, scopedSource)
  const scope = /script\.__scopeId = "([^"]+)"/.exec(module.contents)?.[1]
  assert.equal(scoped.errors, undefined)
  assert.ok(scope)
  assert.ok(scoped.contents.includes(`.a[${scope}]`), scoped.contents)
  assert.match(scoped.contents, /padding:\s*1px/)
  for (const style of ['<style lang="scss">.a{padding:1px}</style>', '<style src="./missing.css"></style>', '<style module>.a{padding:1px}</style>']) {
    assert.ok(plugins.loadSfcStyle(file, `<template><div /></template>${style}`, 0).errors.length, style)
  }
})

test('real browser esbuild channel extracts scaffold SFC CSS in source order; native default emits no CSS', async () => {
  assert.equal(typeof plugins.createVueSfcPlugin, 'function', 'browser style option must not alter default native plugin')
  async function build(browserStyles) {
    return esbuild.build({
      absWorkingDir: ROOT,
      stdin: { contents: "import Fixture from './ui/src/scaffold/App.vue'; export {Fixture}", resolveDir: ROOT },
      outfile: path.join(ROOT, 'target', 'not-written', 'styles.js'),
      bundle: true, write: false, format: 'iife', platform: 'browser', minify: false,
      conditions: ['require', 'default'], mainFields: ['module', 'main'],
      define: { 'process.env.NODE_ENV': '"production"', __VUE_OPTIONS_API__: 'true', __VUE_PROD_DEVTOOLS__: 'false' },
      nodePaths: [path.join(ROOT, 'ui/node_modules')],
      plugins: [plugins.naiveEsmPlugin, plugins.createVueSfcPlugin({ browserStyles })],
      logLevel: 'silent',
    })
  }
  const native = await build(false)
  assert.equal(native.outputFiles.some((f) => f.path.endsWith('.css')), false)
  const browser = await build(true)
  const css = browser.outputFiles.find((f) => f.path.endsWith('.css'))
  assert.ok(css, 'browser emits SFC stylesheet')
  assert.match(css.text, /\.scaffold-root\s*\{/)
  assert.match(css.text, /padding:\s*32px/)
  assert.ok(css.text.indexOf('.scaffold-root') < css.text.indexOf('.scaffold-dialog-description'), 'SFC declaration order')
})

test('real style virtual modules preserve multiple block order in the emitted CSS', async () => {
  assert.equal(typeof plugins.loadSfcModule, 'function')
  assert.equal(typeof plugins.createVueSfcPlugin, 'function')
  const dir = fs.mkdtempSync(path.join(testTempRoot(ROOT), 'layout-style-order-'))
  const source = path.join(dir, 'LayoutOrder.vue')
  fs.writeFileSync(source, '<script setup>const n=1</script><template><div /></template><style>.ordered{padding:3px}</style><style>.ordered{padding:9px}</style>')
  const result = await esbuild.build({
    absWorkingDir: ROOT,
    stdin: { contents: `import C from ${JSON.stringify(source)}; export {C}`, resolveDir: ROOT },
    outfile: path.join(ROOT, 'target', 'not-written', 'order.js'),
    bundle: true, write: false, format: 'iife', platform: 'browser',
    conditions: ['require', 'default'], mainFields: ['module', 'main'],
    define: { 'process.env.NODE_ENV': '"production"', __VUE_OPTIONS_API__: 'true', __VUE_PROD_DEVTOOLS__: 'false' },
    nodePaths: [path.join(ROOT, 'ui/node_modules')],
    plugins: [plugins.createVueSfcPlugin({ browserStyles: true })],
    logLevel: 'silent',
  })
  const css = result.outputFiles.find((f) => f.path.endsWith('.css'))
  assert.ok(css)
  assert.ok(css.text.indexOf('padding: 3px') < css.text.indexOf('padding: 9px'), css.text)
})
