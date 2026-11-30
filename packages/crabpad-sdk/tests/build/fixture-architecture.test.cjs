const test = require('node:test')
const assert = require('node:assert/strict')
const fs = require('node:fs')
const path = require('node:path')
const { spawnSync } = require('node:child_process')

const root = path.resolve(__dirname, '../../../..')
const runtime = path.join(root, 'backend/crates/crabpad-runtime')
const examples = ['controls', 'inputs', 'overlays', 'message-lifecycle', 'naive-follower']

function metadata() {
  const result = spawnSync('cargo', ['metadata', '--offline', '--locked', '--format-version', '1', '--no-deps'], {
    cwd: root, encoding: 'utf8', timeout: 120000,
  })
  assert.ifError(result.error)
  assert.equal(result.status, 0, result.stderr)
  return JSON.parse(result.stdout)
}

function assertFixtureArchitecture(data, files) {
  assert.ok(files.length > 0, 'current native author inputs must remain present')
  assert.deepEqual(files.filter(file => !/\.(vue|js|css)$/.test(file)), [],
    'fixtures contains author inputs only; Rust verification belongs to its crate')
  const product = data.packages.find(item => item.name === 'crabpad')
  const shared = data.packages.find(item => item.name === 'crabpad-runtime')
  assert.ok(product && shared, 'product and independent runtime must exist')
  assert.deepEqual(product.targets.filter(target => target.kind.includes('example')), [],
    'component verification must not compile through the product host')
  for (const name of examples) {
    const target = shared.targets.find(target => target.name === name && target.kind.includes('example'))
    assert.ok(target, `independent runtime example missing: ${name}`)
    assert.equal(path.resolve(target.src_path), path.join(runtime, 'examples', name + '.rs'))
  }
  const hmr = shared.targets.find(target => target.name === 'starter-hmr' && target.kind.includes('test'))
  assert.ok(hmr, 'starter hot replacement must use the actual runtime integration test')
  assert.equal(path.resolve(hmr.src_path), path.join(runtime, 'tests/starter-hmr.rs'))
}

function inputs() {
  return fs.readdirSync(path.join(root, 'packages/crabpad-sdk/tests/fixtures'))
}

test('latest native fixture inputs and Cargo verification targets have independent owners', () => {
  assertFixtureArchitecture(metadata(), inputs())
})

test('fixture oracle rejects a returned Rust host probe among otherwise valid author inputs', () => {
  assert.throws(() => assertFixtureArchitecture(metadata(), [...inputs(), 'obsolete-host.rs']), /fixtures contains author inputs only/)
})

test('fixture oracle rejects a product example even when its source path names the runtime', () => {
  const data = metadata()
  const shared = data.packages.find(item => item.name === 'crabpad-runtime')
  const target = shared.targets.find(item => item.name === 'controls' && item.kind.includes('example'))
  assert.ok(target, 'independent runtime example missing: controls')
  data.packages.find(item => item.name === 'crabpad').targets.push(target)
  assert.throws(() => assertFixtureArchitecture(data, inputs()), /component verification must not compile through the product host/)
})
