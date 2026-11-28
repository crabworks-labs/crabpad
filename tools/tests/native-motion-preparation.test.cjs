const { testTempRoot } = require('./helpers/project-temp.cjs')
// Preparation/CLI wiring unit tests, NOT real scaffold/license/build/native acceptance.
// Real author bytes, real preparer/motionSource, real Vue compiler. Only external
// createScaffold/build adapters and output I/O are substituted; no child is spawned.
const test = require('node:test')
const assert = require('node:assert/strict')
const fs = require('node:fs')
const path = require('node:path')
const vm = require('node:vm')
const { createHash } = require('node:crypto')
const { createRequire } = require('node:module')
const root = path.resolve(__dirname, '../..')
const file = path.join(root, 'tools/prepare-native-live.cjs')
const author = fs.readFileSync(path.join(root, 'backend/tools/fixtures/native-live-acceptance.vue'), 'utf8')
const { parse, compileScript } = require('../../ui/node_modules/@vue/compiler-sfc')
const hash = bytes => createHash('sha256').update(bytes).digest('hex')

function harness({ cli, buildError } = {}) {
  const project = path.join(testTempRoot(root), 'motion-wiring-unit/作者 project')
  const generation = path.join(project, 'target/dev/generation-unit')
  const disk = new Map(), builds = [], stdout = [], stderr = []
  const state = { created: false, createCalls: 0, exitCode: 0 }
  const read = (name, encoding) => {
    const bytes = disk.get(name) || fs.readFileSync(name)
    return encoding ? bytes.toString(encoding) : Buffer.from(bytes)
  }
  const outputFs = {
    readFileSync: read,
    copyFileSync: (from, to) => disk.set(to, read(from)),
    writeFileSync: (name, bytes, options) => {
      if (options?.flag === 'wx' && disk.has(name)) throw new Error('Refusing to overwrite unit output')
      disk.set(name, Buffer.from(bytes))
    },
  }
  const createScaffold = directory => {
    state.createCalls++
    assert.equal(directory, project)
    if (state.created) throw new Error('Scaffold destination already exists')
    state.created = true
    disk.set(path.join(project, 'native/crabpad-native.exe'), Buffer.from('unit adapter, not a runtime'))
    disk.set(path.join(generation, 'assets.manifest.json'), Buffer.from(JSON.stringify({ buildId: 'generation-unit', assets: [{ path: 'dev.json' }] })))
    return project
  }
  const build = async development => {
    const source = read(path.join(project, 'src/App.vue'), 'utf8')
    const config = JSON.parse(read(path.join(project, 'native.config.json'), 'utf8'))
    const { descriptor, errors } = parse(source, { filename: 'App.vue' })
    assert.equal(errors.length, 0, 'prepared author source must parse')
    compileScript(descriptor, { id: 'motion-wiring-unit', inlineTemplate: true })
    builds.push({ development, source, config, descriptor })
    if (buildError) throw buildError
    return generation
  }
  const nativeRequire = createRequire(file)
  const module = { exports: {} }
  const localRequire = name => name === 'node:fs' ? outputFs
    : name === './create-scaffold.cjs' ? { createScaffold }
    : name === path.join(project, 'native/cli.cjs') ? { build }
    : nativeRequire(name)
  localRequire.main = cli ? module : null
  const process = { argv: ['node', file, project, ...(cli || [])], get exitCode() { return state.exitCode }, set exitCode(value) { state.exitCode = value } }
  vm.runInNewContext(fs.readFileSync(file, 'utf8'), {
    require: localRequire, module, exports: module.exports, __dirname: path.dirname(file), process,
    console: { log: value => stdout.push(String(value)), error: value => stderr.push(String(value)) },
  }, { filename: file })
  return { api: module.exports, project, generation, disk, builds, state, stdout, stderr,
    readAuthor: () => read(path.join(project, 'src/App.vue'), 'utf8') }
}

function assertMotion(h, mode, result) {
  const source = h.readAuthor(), built = h.builds[0]
  assert.notEqual(source, author, 'motion preparation must not silently copy the interactive page')
  assert.ok(source.includes('Animated card'), 'real authored motion element must be preserved')
  assert.match(source, /<Transition name="motion">/)
  assert.match(source, /v-if="shown"/)
  assert.match(source, /if \(\+\+changes === 6\) clearInterval\(timer\)/)
  assert.doesNotMatch(source, /<AppConfigProvider|<Notices|KernelBridge|dispatchEvent/)
  assert.ok(source.includes(parse(author).descriptor.styles[0].content), 'the exact authored style must survive preparation')
  if (mode === 'motion-slow') assert.match(source, /transition-duration:3000ms !important/)
  else assert.doesNotMatch(source, /transition-duration:3000ms/)
  assert.equal(result.fixture, mode)
  assert.equal(result.status, 'PREPARED_NOT_LIVE_ACCEPTED')
  assert.equal(result.project, h.project)
  assert.equal(result.directory, h.generation)
  assert.equal(result.author.sha256, hash(Buffer.from(source)))
  assert.equal(result.author.size, Buffer.byteLength(source))
  assert.equal(built.development, true)
  assert.equal(built.config.width, 960)
  assert.equal(built.config.height, 760)
  assert.equal(built.config.title, mode === 'motion-slow' ? 'Native motion slow control' : 'Native motion timing')
  assert.equal(built.config.reducedMotion, 'no-preference')
  assert.equal(h.builds.length, 1)
  const metadata = JSON.parse(h.disk.get(path.join(h.project, 'live-preparation.json')).toString())
  assert.equal(metadata.fixture, mode)
  assert.equal(metadata.author.sha256, result.author.sha256)
  assert.match(result.boundaries.join(' '), /not.*accept|not.*evidence|remain.*required|No GUI/i)
}

test('default preparation remains byte-identical to the interactive author fixture', async () => {
  const h = harness()
  const result = await h.api.prepare(h.project)
  assert.equal(h.readAuthor(), author)
  assert.equal(result.status, 'PREPARED_NOT_LIVE_ACCEPTED')
  assert.equal(h.builds.length, 1)
  assert.equal(h.builds[0].development, true)
  assert.equal(h.builds[0].config.title, 'Native live acceptance')
})

for (const mode of ['motion', 'motion-slow']) {
  test('prepare wires the real ' + mode + ' source before development build and identity capture', async () => {
    const h = harness()
    const result = await h.api.prepare(h.project, { mode })
    assertMotion(h, mode, result)
  })
}

for (const [name, options] of [
  ['null options', null], ['array options', []], ['unknown mode', { mode: 'arbitrary' }],
  ['non-string mode', { mode: true }], ['extra option', { mode: 'motion', force: true }],
]) {
  test('invalid preparation rejects ' + name + ' before output creation', async () => {
    const h = harness()
    await assert.rejects(() => h.api.prepare(h.project, options), /Invalid live preparation.*options|Invalid live preparation.*mode/)
    assert.equal(h.state.createCalls, 0, 'invalid configuration must not create partial projects')
    assert.equal(h.disk.size, 0)
  })
}

test('development build failure cannot publish prepared metadata', async () => {
  const h = harness({ buildError: new Error('EXTERNAL_BUILD_DENIED_UNIT_CONTROL') })
  await assert.rejects(() => h.api.prepare(h.project, { mode: 'motion' }), /EXTERNAL_BUILD_DENIED_UNIT_CONTROL/)
  assert.equal(h.disk.has(path.join(h.project, 'live-preparation.json')), false)
})

for (const [flag, mode] of [['--motion', 'motion'], ['--motion-slow', 'motion-slow']]) {
  test('CLI ' + flag + ' dispatches the corresponding real preparation branch', async () => {
    const h = harness({ cli: [flag] })
    await new Promise(resolve => setImmediate(resolve))
    assert.equal(h.state.exitCode, 0, h.stderr.join('\n'))
    assert.equal(h.stderr.length, 0)
    assert.equal(h.stdout.length, 1)
    assertMotion(h, mode, JSON.parse(h.stdout[0]))
  })
}

test('CLI rejects unknown flags without creating a project', async () => {
  const h = harness({ cli: ['--unknown'] })
  await new Promise(resolve => setImmediate(resolve))
  assert.equal(h.state.exitCode, 1)
  assert.equal(h.state.createCalls, 0)
  assert.equal(h.disk.size, 0)
  assert.match(h.stderr.join(' '), /Usage:/)
})
