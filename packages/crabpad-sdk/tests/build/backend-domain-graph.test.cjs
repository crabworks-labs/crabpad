const test = require('node:test')
const assert = require('node:assert/strict')
const path = require('node:path')
const { spawnSync } = require('node:child_process')

const root = path.resolve(__dirname, '../../../..')
const domains = ['crabpad-assets', 'crabpad-text', 'crabpad-editor', 'crabpad-workspace',
  'crabpad-store', 'crabpad-plugins', 'crabpad-meeting']

function graph() {
  const result = spawnSync('cargo', ['metadata', '--offline', '--locked', '--format-version', '1'], {
    cwd: root, encoding: 'utf8', timeout: 120000, maxBuffer: 16 * 1024 * 1024,
  })
  assert.ifError(result.error)
  assert.equal(result.status, 0, result.stderr)
  return JSON.parse(result.stdout)
}

function assertDomainGraph(data, name) {
  const packages = new Map(data.packages.map(item => [item.id, item]))
  const nodes = new Map(data.resolve.nodes.map(item => [item.id, item]))
  const start = data.packages.find(item => item.name === name)
  assert.ok(start, `missing independent business crate: ${name}`)
  const seen = new Set()
  const pending = [start.id]
  while (pending.length) {
    const id = pending.pop()
    if (seen.has(id)) continue
    seen.add(id)
    const item = packages.get(id)
    assert.ok(item, `missing resolved package: ${id}`)
    assert.equal(/^(?:crabpad|crabpad-runtime|wgpu(?:-.*)?|winit|rquickjs(?:-.*)?)$/.test(item.name), false,
      `${name} pulls host/rendering dependency: ${item.name}`)
    const node = nodes.get(id)
    assert.ok(node, `missing resolved node: ${item.name}`)
    pending.push(...node.dependencies)
  }
  return seen
}

for (const name of domains) {
  test(`${name} is a real independent business crate without a host/rendering dependency`, () => {
    assertDomainGraph(graph(), name)
  })
}

test('business dependency oracle rejects a real renderer edge even when the manifest remains valid', () => {
  const data = graph()
  const editor = data.packages.find(item => item.name === 'crabpad-editor')
  const renderer = data.packages.find(item => item.name === 'crabpad-runtime')
  assert.ok(editor, 'missing independent business crate: crabpad-editor')
  assert.ok(renderer)
  data.resolve.nodes.find(item => item.id === editor.id).dependencies.push(renderer.id)
  assert.throws(() => assertDomainGraph(data, 'crabpad-editor'), /pulls host\/rendering dependency: crabpad-runtime/)
})

module.exports = { assertDomainGraph }
