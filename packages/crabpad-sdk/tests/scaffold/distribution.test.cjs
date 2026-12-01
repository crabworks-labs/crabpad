const { testTempRoot } = require('../helpers/project-temp.cjs')
const test = require('node:test')
const assert = require('node:assert/strict')
const fs = require('node:fs')
const path = require('node:path')
const { spawnSync } = require('node:child_process')
const { withResourceLockSync } = require('../../testing/resource-lock.cjs')
const root = path.resolve(__dirname, '../../../..')

function invoke(cwd, entry, ...args) {
  const result = spawnSync(process.execPath, [entry, ...args], {
    cwd, encoding: 'utf8', timeout: 180000, windowsHide: true,
    env: { ...process.env, CRABPAD_NODE_MODULES: path.join(root, 'ui/node_modules') },
  })
  return result
}

function checkCandidate(t, parent, directory, generation) {
  const unexpected = ['entry.js', 'author.css', 'dev.json'].filter(name => fs.existsSync(path.join(directory, name)))
  const missing = ['distribution.manifest.json', 'run.cmd', 'README.md', 'CANDIDATE_ONLY.txt', 'crabpad-native.exe'].filter(name => !fs.existsSync(path.join(directory, name)))
  t.diagnostic(`Standalone package evidence=${parent}; unexpected=${JSON.stringify(unexpected)} missing=${JSON.stringify(missing)}`)
  assert.deepEqual({ unexpected, missing }, { unexpected: [], missing: [] }, 'package must contain only runtime resources and a complete distribution inventory')
  const manifest = JSON.parse(fs.readFileSync(path.join(directory, 'distribution.manifest.json'), 'utf8'))
  assert.equal(manifest.status, 'CANDIDATE_ONLY')
  assert.equal(manifest.runtimeVerified, false)
  assert.equal(manifest.licensesComplete, false)
  for (const file of ['crabpad-native.exe', 'assets.manifest.json', 'run.cmd', 'README.md', 'CANDIDATE_ONLY.txt']) {
    assert.ok(manifest.files.some(entry => entry.path === file), `distribution inventory must cover ${file}`)
  }
  for (const file of ['third-party/inventory.json', 'third-party/NOTICES.md']) {
    assert.ok(fs.existsSync(path.join(directory, file)), `standalone candidate must carry complete inventoried original materials: ${file}`)
    assert.ok(manifest.files.some(entry => entry.path === file), `distribution inventory must cover ${file}`)
  }
  const licenses = JSON.parse(fs.readFileSync(path.join(directory, 'third-party/inventory.json')))
  assert.equal(licenses.schemaVersion, 1)
  assert.equal(licenses.status, 'INVENTORY_NOT_DISTRIBUTION_CLEARANCE')
  for (const name of ['naive-ui', 'vueuc', 'css-render', '@css-render/plugin-bem']) {
    assert.equal(licenses.packages.filter(pkg => pkg.ecosystem === 'npm' && pkg.name === name).length, 1, 'the component library and its dependencies appear exactly once as actual npm identities')
  }
  assert.equal(licenses.buildId, generation)
  assert.ok(licenses.packages.some(pkg => pkg.ecosystem === 'npm' && pkg.name === '@vue/runtime-core'))
  assert.equal(licenses.packages.some(pkg => pkg.ecosystem === 'npm' && pkg.name === '@vue/runtime-dom'), false)
  assert.ok(licenses.packages.some(pkg => pkg.ecosystem === 'cargo' && pkg.name === 'crabpad-runtime'))
  assert.ok(licenses.packages.filter(pkg => pkg.ecosystem === 'cargo').every(pkg => !('manifest' in pkg) && !('directory' in pkg)))
  const { verifyStandaloneCandidate } = require('../../project/scaffold-package.cjs')
  const verified = verifyStandaloneCandidate(directory, generation)
  assert.equal(verified.status, 'CANDIDATE_ONLY')
  const check = spawnSync(path.join(directory, 'crabpad-native.exe'), ['--root', directory, '--check'], {
    cwd: parent, encoding: 'utf8', timeout: 120000,
  })
  assert.ifError(check.error)
  assert.equal(check.status, 0, check.stderr || check.stdout)
}

test('SDK E2E: export, init, test, build scoped components, reject bad edits and verify the candidate', t => {
  const parent = fs.mkdtempSync(path.join(testTempRoot(root), 'starter-e2e-'))
  const sdk = path.join(parent, 'local sdk')
  const cli = path.join(sdk, 'cli/crabpad-sdk.cjs')
  const project = path.join(parent, '独立 作者页')
  const kit = invoke(parent, path.join(root, 'packages/crabpad-sdk/cli/package-sdk.cjs'), sdk)
  assert.ifError(kit.error)
  assert.equal(kit.status, 0, kit.stdout + kit.stderr)
  assert.equal(fs.existsSync(path.join(sdk, 'tests')), false, 'SDK repository suites stay in source')
  assert.equal(fs.existsSync(path.join(sdk, 'starter/native/tests')), false, 'SDK repository suites do not enter the starter')
  assert.equal(fs.existsSync(path.join(sdk, 'Cargo.toml')), false)
  assert.equal(fs.globSync('**/editor-shim.js', { cwd: sdk }).length, 0, 'SDK must not distribute the editor-specific shim')
  assert.equal(fs.globSync('**/components.v1.json', { cwd: sdk }).length, 0, 'the retired provenance snapshot is not distributed')
  assert.equal(fs.existsSync(path.join(sdk, 'starter/native/components.tbl')), true, 'the compiled component table ships as an ordinary build output')
  const template = path.join(sdk, 'starter/src/counter.js')
  const original = fs.readFileSync(template)
  fs.appendFileSync(template, '// tampered')
  const badKit = invoke(parent, cli, 'init', project)
  assert.ifError(badKit.error)
  assert.notEqual(badKit.status, 0, badKit.stdout)
  assert.match(badKit.stderr, /SDK starter changed/)
  assert.equal(fs.existsSync(project), false)
  fs.writeFileSync(template, original)
  const initialized = invoke(parent, cli, 'init', project)
  assert.ifError(initialized.error)
  assert.equal(initialized.status, 0, initialized.stdout + initialized.stderr)
  assert.equal(fs.existsSync(path.join(root, 'platform')), false, 'no duplicate repository adapter directory')
  for (const file of ['vue-native.js', 'cssr-native.js']) {
    const source = fs.readFileSync(path.join(root, 'packages/crabpad-sdk/vue-native', file))
    assert.deepEqual(fs.readFileSync(path.join(sdk, 'starter/native/vue-native', file)), source)
    assert.deepEqual(fs.readFileSync(path.join(project, 'native/vue-native', file)), source)
  }
  const run = mode => invoke(project, cli, mode)
  const tested = run('test')
  assert.ifError(tested.error)
  assert.equal(tested.status, 0, tested.stdout + tested.stderr)
  assert.match(tested.stdout, /# pass 2/)
  const author = path.join(project, 'src/crabpad.vue')
  fs.writeFileSync(author, `<script setup>import Child from './Child.vue'; import { ref } from 'vue'; const count=ref(0)</script>
<template><main class="page"><h1>Independent source</h1><button @click="count++">Count: {{count}}</button><Child/></main></template>
<style scoped>.page { padding: 24px; gap: 12px; display: flex; flex-direction: column; align-items: flex-start; } h1 { color:#f02040; font-size:24px; }</style>`)
  fs.writeFileSync(path.join(project, 'src/Child.vue'), '<template><h1 class="child">Pure template child</h1></template><style scoped>.child { color:#164fed; font-size:20px; }</style>')
  const first = run('build')
  fs.writeFileSync(path.join(parent, 'build.log'), `${first.stdout || ''}${first.stderr || ''}`)
  assert.ifError(first.error)
  assert.equal(first.status, 0, first.stderr || first.stdout)
  const pointer = path.join(project, 'target/current.txt')
  const generation = fs.readFileSync(pointer, 'utf8').trim()
  const directory = path.join(project, 'target/build', generation)
  const table = fs.readFileSync(path.join(directory, 'author.tbl'), 'utf8')
  assert.ok(new Set([...table.matchAll(/data-v-[a-z0-9]+/g)].map(match => match[0])).size >= 2, 'parent and child scopes must be distinct')
  const png = path.join(parent, 'author.png')
  const image = withResourceLockSync('gpu-renderer', () => spawnSync(
    path.join(project, 'native/crabpad-native.exe'), ['--root', directory, '--shot', png],
    { cwd: parent, encoding: 'utf8', timeout: 120000 },
  ))
  assert.ifError(image.error)
  assert.equal(image.status, 0, image.stderr || image.stdout)
  const decoded = require('../../../../packages/crabpad-sdk/crabpad/reference/check-webref.cjs').decodePng(png)
  const pixels = decoded.px
  let red = 0, blue = 0
  for (let i = 0; i < pixels.length; i += decoded.ch) {
    if (pixels[i] > 170 && pixels[i + 1] < 90 && pixels[i + 2] < 130) red++
    if (pixels[i + 2] > 160 && pixels[i] < 70 && pixels[i + 1] < 130) blue++
  }
  assert.ok(red > 20 && blue > 20, `scope colors must both reach GPU: red=${red} blue=${blue}`)
  const before = fs.readFileSync(author, 'utf8')
  fs.writeFileSync(author, '<script setup>const = broken;</script>')
  const bad = run('build')
  fs.writeFileSync(path.join(parent, 'bad-build.log'), `${bad.stdout || ''}${bad.stderr || ''}`)
  assert.ifError(bad.error)
  assert.ok(Number.isInteger(bad.status) && bad.status > 0, `invalid source must fail compilation: ${bad.stderr || bad.stdout}`)
  assert.equal(fs.readFileSync(pointer, 'utf8').trim(), generation, 'failed build cannot claim a new successful generation')
  fs.writeFileSync(author, before)
  const packaged = run('package')
  fs.writeFileSync(path.join(parent, 'package.log'), `${packaged.stdout || ''}${packaged.stderr || ''}`)
  assert.ifError(packaged.error)
  assert.equal(packaged.status, 0, packaged.stderr || packaged.stdout)
  assert.match(packaged.stdout, /# pass 2[\s\S]*build: PASS[\s\S]*package: CANDIDATE_ONLY/)
  const packagedGeneration = fs.readFileSync(pointer, 'utf8').trim()
  checkCandidate(t, parent, path.join(project, 'target/package', packagedGeneration), packagedGeneration)
  t.diagnostic(`SDK E2E evidence=${parent}; shared installed JS dependencies, not offline distribution certification`)
})
