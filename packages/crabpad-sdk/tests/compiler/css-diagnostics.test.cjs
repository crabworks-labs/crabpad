const { testTempRoot } = require('../helpers/project-temp.cjs')
const test = require('node:test')
const assert = require('node:assert/strict')
const fs = require('node:fs')
const path = require('node:path')
const { spawnSync } = require('node:child_process')
const { selectedTarget } = require('../helpers/cargo-target.cjs')
const root = path.resolve(__dirname, '../../../..')

function audit(source) {
  const out = fs.mkdtempSync(path.join(testTempRoot(root), 'css-diagnostics-'))
  const table = path.join(out, 'author.tbl')
  fs.writeFileSync(table, source)
  const result = spawnSync(path.join(selectedTarget(), 'release/crabpad-native.exe'), ['--audit-css', table], {
    cwd: root, encoding: 'utf8', timeout: 120000,
  })
  assert.ifError(result.error)
  fs.writeFileSync(path.join(out, 'stdout.log'), result.stdout || '')
  fs.writeFileSync(path.join(out, 'stderr.log'), result.stderr || '')
  return result
}

test('runtime CSS audit reports bounded consumed declarations rather than only recognized property names', () => {
  const result = audit('#source\tAuthor.vue\t12\t3\t.card\n1000\t,,,card,,,\topacity\t0.5\tletter-spacing\t2px\ttext-decoration-line\tunderline\twidth\tmin(100px, 50%)\n')
  assert.equal(result.status, 0, `${result.stdout || ''}${result.stderr || ''}`)
  const report = JSON.parse(result.stdout)
  assert.equal(report.declarations.length, 4)
  assert.equal(report.failures, 0)
  assert.deepEqual(report.declarations.map(row => row.property), ['opacity', 'letter-spacing', 'text-decoration-line', 'width'])
  for (const row of report.declarations) {
    assert.ok(['supported', 'bounded'].includes(row.status), JSON.stringify(row))
    assert.equal(row.file, 'Author.vue')
    assert.equal(row.line, 12)
    assert.equal(row.selector, '.card')
  }
})

test('runtime CSS audit distinguishes unsupported, invalid values and legacy recognition without silently passing', () => {
  const result = audit('#source\tAuthor.vue\t8\t5\t.bad\n1000\t,,,bad,,,\tfilter\tblur(2px)\topacity\tNaN\tcolor\tnot-a-color\tdisplay\tcontents\twidth\t50bananas\tdefinitely-unknown\tinherit\n')
  assert.notEqual(result.status, 0)
  const report = JSON.parse(result.stdout)
  assert.equal(report.failures, 6)
  const status = Object.fromEntries(report.declarations.map(row => [row.property, row.status]))
  assert.deepEqual(status, { filter: 'unsupported', opacity: 'invalid', color: 'invalid', display: 'unsupported', width: 'invalid', 'definitely-unknown': 'unsupported' })
  for (const row of report.declarations) {
    assert.equal(row.file, 'Author.vue')
    assert.equal(row.line, 8)
    assert.equal(row.column, 5)
    assert.equal(row.selector, '.bad')
    assert.ok(row.reason.length)
  }
})

test('SFC diagnostic locations point to the original author file and declarations after scoped rewriting', () => {
  const { loadSfcStyle } = require('../helpers/native-ui-compiler.cjs')
  const source = '<template><div /></template>\n<style scoped>\n.card {\n color: red;\n width: 20px;\n}\n</style>'
  const result = loadSfcStyle('Author.vue', source, 0)
  assert.equal(result.errors, undefined)
  assert.equal(result.locations.length, 2)
  assert.deepEqual(result.locations.map(row => ({ property: row.property, line: row.line, column: row.column })), [
    { property: 'color', line: 4, column: 2 }, { property: 'width', line: 5, column: 2 },
  ])
  for (const row of result.locations) {
    assert.equal(row.file, 'Author.vue')
    assert.match(row.selector, /^\.card\[data-v-/)
  }
})

test('CSS audit uses the rendering tokenizer for calc shorthand and viewport expressions', () => {
  const result = audit('1000\t,,,card,,,\tinset\tcalc(20% + 2px) 0\twidth\tcalc(10vw + 12px)\theight\t20vh\n')
  assert.equal(result.status, 0, `${result.stdout || ''}${result.stderr || ''}`)
  const report = JSON.parse(result.stdout)
  assert.equal(report.failures, 0)
  assert.equal(report.declarations.length, 3)
  assert.ok(report.declarations.every(row => row.status === 'bounded'))
})

test('CSS audit preserves pointer-events all as the native hit-enabled alias without accepting unknown values', () => {
  const valid = audit('1000\t,,,overlay,,,\tpointer-events\tall\n')
  assert.equal(valid.status, 0, `${valid.stdout || ''}${valid.stderr || ''}`)
  const report = JSON.parse(valid.stdout)
  assert.equal(report.failures, 0)
  assert.equal(report.declarations[0].status, 'bounded', 'all is a native alias, not full SVG painted-area semantics')
  const invalid = audit('1000\t,,,overlay,,,\tpointer-events\tdefinitely-not-valid\n')
  assert.notEqual(invalid.status, 0)
  assert.equal(JSON.parse(invalid.stdout).declarations[0].status, 'invalid')
})

test('CSS audit validates computed outline lengths through the renderer resolver instead of rejecting raw calc', () => {
  const valid = audit('1000\t,,,focus,,,\toutline-width\tcalc(1px + 1px)\toutline-offset\tcalc(1px + 3px)\n')
  assert.equal(valid.status, 0, `${valid.stdout || ''}${valid.stderr || ''}`)
  const report = JSON.parse(valid.stdout)
  assert.equal(report.failures, 0)
  assert.ok(report.declarations.every(row => row.status === 'bounded'))
  const invalid = audit('1000\t,,,focus,,,\toutline-offset\tcalc(1px + broken)\n')
  assert.notEqual(invalid.status, 0)
  assert.equal(JSON.parse(invalid.stdout).declarations[0].status, 'invalid')
})

test('CSS audit does not certify units or CSS-wide keywords that the property consumer ignores', () => {
  const result = audit('1000\t,,,card,,,\tfont-size\t50%\tline-height\t50%\tstroke-width\t20%\topacity\tinherit\tborder\t2px dashed red\n')
  assert.notEqual(result.status, 0)
  const report = JSON.parse(result.stdout)
  assert.equal(report.failures, 5)
  assert.ok(report.declarations.every(row => row.status === 'unsupported'), JSON.stringify(report))
})
