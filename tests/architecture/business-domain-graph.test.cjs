const test = require('node:test')
const assert = require('node:assert/strict')
const fs = require('node:fs')
const path = require('node:path')
const { spawnSync } = require('node:child_process')

const root = path.resolve(__dirname, '../..')
const domains = ['crabpad-text', 'crabpad-editor', 'crabpad-workspace',
  'crabpad-store', 'crabpad-plugins', 'crabpad-meeting']
const localPackages = ['crabpad', 'crabpad-app', 'crabpad-check', ...domains].sort()
const forbiddenBundleNames = [
  ['ui', 'bundle'].join('-'),
  ['app', 'bundle'].join('-'),
  ['chrome', 'bundle'].join('-'),
  ['vue', 'bundle'].join('-'),
  ['app-full', 'bundle'].join('-'),
]
const skippedDirectories = new Set(['.git', '.tmp', '.artifacts', '.zwork', 'dist', 'node_modules', 'target'])
const sourceExtensions = new Set(['.cjs', '.js', '.json', '.md', '.mjs', '.rs', '.toml', '.ts', '.vue', '.yml', '.yaml'])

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
    assert.equal(/^(?:crabpad(?:-app|-check)?|crabpad-runtime|wgpu(?:-.*)?|winit|rquickjs(?:-.*)?)$/.test(item.name), false,
      `${name} pulls host/rendering dependency: ${item.name}`)
    const node = nodes.get(id)
    assert.ok(node, `missing resolved node: ${item.name}`)
    pending.push(...node.dependencies)
  }
  return seen
}

function workspacePackages(data) {
  const memberIds = new Set(data.workspace_members)
  return data.packages.filter(item => memberIds.has(item.id))
}

function assertNoDirectWindowsHostDependencies(data) {
  for (const item of workspacePackages(data)) {
    for (const dependency of item.dependencies) {
      assert.equal(['winit', 'windows-sys'].includes(dependency.name), false,
        `${item.name} must not directly depend on ${dependency.name}; system audio belongs in the SDK`)
    }
  }
}

function sourceFiles(directory) {
  const files = []
  for (const entry of fs.readdirSync(directory, { withFileTypes: true })) {
    if (entry.isDirectory() && skippedDirectories.has(entry.name)) continue
    const absolute = path.join(directory, entry.name)
    if (entry.isDirectory()) files.push(...sourceFiles(absolute))
    else if (sourceExtensions.has(path.extname(entry.name).toLowerCase())) files.push(absolute)
  }
  return files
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

test('all nine local Rust packages have no direct winit or windows-sys dependency', () => {
  const data = graph()
  const actual = workspacePackages(data).map(item => item.name).sort()
  assert.deepEqual(actual, localPackages, 'the app workspace must own exactly nine Rust packages')
  assertNoDirectWindowsHostDependencies(data)

  const meeting = data.packages.find(item => item.name === 'crabpad-meeting')
  assert.ok(meeting)
  meeting.dependencies.push({ name: 'windows-sys' })
  assert.throws(() => assertNoDirectWindowsHostDependencies(data), /crabpad-meeting must not directly depend on windows-sys/)
})

// Every business crate is declared as a workspace member of this application
// repository; the SDK checkout (sibling) owns only shared host/runtime crates.
test('six business crates live in the application workspace, outside the shared SDK crates', () => {
  const data = graph()
  const names = workspacePackages(data).map(item => item.name)
  for (const name of domains) assert.ok(names.includes(name), `workspace must own ${name}`)
  for (const name of ['crabpad-runtime', 'crabpad-assets', 'crabpad-stylec']) {
    assert.equal(names.includes(name), false, `shared SDK crate must not be a business workspace member: ${name}`)
  }
  assert.deepEqual([...names].sort(), localPackages,
    'the application workspace owns exactly the product binary, assembly/check crates and six domain crates')
})

test('retired app directories, table file, and old bundle labels stay absent', () => {
  for (const relativePath of ['packages', 'backend', 'crabpad.js', path.join('ui', 'native')]) {
    assert.equal(fs.existsSync(path.join(root, relativePath)), false, `retired path must stay absent: ${relativePath}`)
  }

  const files = sourceFiles(root)
  const oldStyleTable = ['native', 'styles.tbl'].join('-')
  assert.deepEqual(files.filter(file => path.basename(file) === oldStyleTable), [], 'the checked-in native styles table must stay deleted')

  const found = []
  for (const file of files) {
    const content = fs.readFileSync(file, 'utf8')
    for (const name of forbiddenBundleNames) {
      if (content.includes(name)) found.push(`${path.relative(root, file)}: ${name}`)
    }
  }
  assert.deepEqual(found, [], `retired bundle labels must not return:\n${found.join('\n')}`)
})

module.exports = { assertDomainGraph, assertNoDirectWindowsHostDependencies, domains }
