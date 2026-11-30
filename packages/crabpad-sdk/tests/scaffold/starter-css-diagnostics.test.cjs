const { testTempRoot } = require('../helpers/project-temp.cjs')
const test = require('node:test')
const assert = require('node:assert/strict')
const fs = require('node:fs')
const path = require('node:path')
const { spawnSync } = require('node:child_process')
const { createScaffold } = require('../../export/create-scaffold.cjs')
const { loadProjectConfig } = require('../../project/project-config.cjs')
const root = path.resolve(__dirname, '../../../..')

function build(project, directory, name) {
  const result = spawnSync(process.execPath, [path.join(project, 'native/cli.cjs'), 'build'], {
    cwd: root, encoding: 'utf8', timeout: 120000,
    env: { ...process.env, CRABPAD_NODE_MODULES: path.join(root, 'ui/node_modules') },
  })
  fs.writeFileSync(path.join(directory, `${name}.log`), `${result.stdout || ''}${result.stderr || ''}`, { flag: 'wx' })
  assert.ifError(result.error)
  return result
}

test('starter author CSS diagnostics reject unsupported or invalid values before publishing a generation', { timeout: 360000 }, t => {
  const directory = fs.mkdtempSync(path.join(testTempRoot(root), 'starter-css-diagnostics-'))
  const project = path.join(directory, '作者 页面')
  createScaffold(project)
  const { entryFile: file } = loadProjectConfig(project)
  const source = '<template><main class="page">Author CSS</main></template>\n<style scoped>\n.page {\n  color: red;\n  opacity: 0.5;\n}\n</style>'
  fs.writeFileSync(file, source)
  const good = build(project, directory, 'valid')
  assert.equal(good.status, 0, `${good.stdout || ''}${good.stderr || ''}`)
  const pointer = path.join(project, 'target/current.txt')
  const generation = fs.readFileSync(pointer, 'utf8')
  for (const [name, declaration, status] of [['unsupported', 'filter: blur(2px)', 'unsupported'], ['invalid', 'color: not-a-color', 'invalid']]) {
    fs.writeFileSync(file, source.replace('opacity: 0.5', declaration))
    const result = build(project, directory, name)
    assert.notEqual(result.status, 0, `${declaration}: cannot be a successful author build`)
    const output = `${result.stdout || ''}${result.stderr || ''}`
    assert.ok(output.includes(`${path.basename(file)}:5:3`) && output.includes(status) && output.includes(declaration.split(':')[0]), output)
    assert.equal(fs.readFileSync(pointer, 'utf8'), generation, 'rejected CSS leaves the last accepted generation intact')
  }
  fs.writeFileSync(file, source)
  const recovered = build(project, directory, 'recovered')
  assert.equal(recovered.status, 0, `${recovered.stdout || ''}${recovered.stderr || ''}`)
  const output = path.join(project, 'target/build', fs.readFileSync(pointer, 'utf8').trim())
  const report = JSON.parse(fs.readFileSync(path.join(output, 'css-diagnostics.json'), 'utf8'))
  assert.equal(report.failures, 0)
  assert.deepEqual(report.declarations.map(row => row.property), ['color', 'opacity'])
  assert.ok(report.declarations.every(row => row.file.endsWith(path.basename(file)) && row.selector.includes('.page')))
  t.diagnostic(`Author CSS build evidence=${directory}`)
})
