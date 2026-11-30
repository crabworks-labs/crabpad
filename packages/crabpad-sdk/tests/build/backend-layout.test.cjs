const test = require('node:test')
const assert = require('node:assert/strict')
const path = require('node:path')
const fs = require('node:fs')
const { spawnSync } = require('node:child_process')

const root = path.resolve(__dirname, '../../../..')
const backend = path.join(root, 'backend')
const normalize = file => path.resolve(file).replace(/\\/g, '/').toLowerCase()

function metadata(cwd) {
  assert.ok(fs.existsSync(cwd), 'backend directory must exist before Cargo invocation')
  const result = spawnSync('cargo', ['metadata', '--offline', '--locked', '--format-version', '1', '--no-deps'], {
    cwd, encoding: 'utf8', timeout: 120000,
    env: Object.fromEntries(Object.entries(process.env).filter(([key]) => key !== 'CARGO_TARGET_DIR')),
  })
  assert.ifError(result.error)
  assert.equal(result.status, 0, result.stderr)
  return JSON.parse(result.stdout)
}

function assertBackendLayout(data) {
  assert.equal(normalize(data.workspace_root), normalize(root), 'workspace root must remain the checkout')
  assert.equal(normalize(data.target_directory), normalize(path.join(root, 'target')), 'default output must remain the checkout target')
  const product = data.packages.find(item => item.name === 'crabpad')
  assert.ok(product, 'product package must still exist')
  assert.equal(normalize(product.manifest_path), normalize(path.join(backend, 'Cargo.toml')), 'product manifest must be inside backend')
  for (const item of data.packages) {
    assert.ok(normalize(item.manifest_path).startsWith(normalize(backend) + '/'), `workspace package outside backend: ${item.name}`)
    for (const target of item.targets) {
      assert.ok(normalize(target.src_path).startsWith(normalize(backend) + '/'), `compilation entry outside backend: ${target.name}: ${target.src_path}`)
    }
  }
  const binaries = product.targets.filter(target => target.kind.includes('bin')).map(target => target.name).sort()
  assert.deepEqual(binaries, ['crabpad', 'crabpad-tools', 'k0'])
  assert.deepEqual(data.workspace_default_members, [product.id], 'bare Cargo commands must keep product-only defaults')
}

test('real Cargo workspace owns every Rust compilation entry under backend', () => {
  assertBackendLayout(metadata(root))
})

test('Cargo invoked inside backend uses the same workspace and output directory', () => {
  assertBackendLayout(metadata(backend))
})

test('layout oracle rejects a root product manifest despite otherwise valid metadata', () => {
  const data = metadata(root)
  const product = data.packages.find(item => item.name === 'crabpad')
  product.manifest_path = path.join(root, 'Cargo.toml')
  assert.throws(() => assertBackendLayout(data), /product manifest must be inside backend/)
})
