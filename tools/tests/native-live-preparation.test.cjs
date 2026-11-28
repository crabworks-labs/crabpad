const { testTempRoot } = require('./helpers/project-temp.cjs')
const test = require('node:test')
const assert = require('node:assert/strict')
const fs = require('node:fs')
const path = require('node:path')
const { createHash } = require('node:crypto')
const root = path.resolve(__dirname, '../..')
const hash = file => createHash('sha256').update(fs.readFileSync(file)).digest('hex')

test('the live demonstration uses normal interaction timing, not a slow capture setting', () => {
  const source = fs.readFileSync(path.join(root, 'backend/tools/fixtures/native-live-acceptance.vue'), 'utf8')
  const active = /\.motion-enter-active,\.motion-leave-active\s*\{([^}]+)\}/.exec(source)?.[1]
  assert.ok(active, 'the demonstrated transition must have an explicit duration')
  assert.match(active, /opacity 300ms/, 'opacity should complete in 300ms')
  assert.match(active, /transform 300ms/, 'motion should complete in 300ms')
  assert.doesNotMatch(active, /24000ms/, 'a midpoint capture delay is not a demonstration default')
})

test('native live acceptance can be regenerated as a new sealed author dev project', { timeout: 180000 }, async t => {
  const generator = path.join(root, 'tools/prepare-native-live.cjs')
  assert.ok(fs.existsSync(generator), 'the live author fixture must have a reproducible source generator')
  const { prepare } = require(generator)
  const parent = fs.mkdtempSync(path.join(testTempRoot(root), 'native-live-'))
  const project = path.join(parent, '作者 live')
  const previousModules = process.env.CRABPAD_NODE_MODULES
  process.env.CRABPAD_NODE_MODULES = path.join(root, 'ui/node_modules')
  let result
  try { result = await prepare(project) }
  finally {
    if (previousModules === undefined) delete process.env.CRABPAD_NODE_MODULES
    else process.env.CRABPAD_NODE_MODULES = previousModules
  }
  assert.equal(result.status, 'PREPARED_NOT_LIVE_ACCEPTED')
  assert.equal(result.project, project)
  const fixture = path.join(root, 'backend/tools/fixtures/native-live-acceptance.vue')
  assert.equal(hash(path.join(project, 'src/App.vue')), hash(fixture))
  const config = JSON.parse(fs.readFileSync(path.join(project, 'native.config.json'), 'utf8'))
  assert.equal(config.title, 'Native live acceptance')
  assert.equal(config.width, 960)
  assert.equal(config.height, 760)
  const generation = JSON.parse(fs.readFileSync(path.join(result.directory, 'assets.manifest.json'), 'utf8'))
  assert.equal(generation.buildId, result.buildId)
  assert.ok(generation.assets.some(asset => asset.path === 'dev.json'))
  assert.equal(hash(result.runtime.path), result.runtime.sha256)
  assert.equal(result.author.sha256, hash(fixture))
  assert.equal(fs.existsSync(path.join(project, 'live-preparation.json')), true)
  const before = hash(path.join(project, 'src/App.vue'))
  await assert.rejects(() => prepare(project), /already exists|overwrite/)
  assert.equal(hash(path.join(project, 'src/App.vue')), before)
  t.diagnostic(`live fixture preparation evidence=${parent}; no GUI action or live verdict was performed`)
})
