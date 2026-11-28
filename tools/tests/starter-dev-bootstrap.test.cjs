const { testTempRoot } = require('./helpers/project-temp.cjs')
const test = require('node:test')
const assert = require('node:assert/strict')
const fs = require('node:fs')
const path = require('node:path')
const { spawnSync } = require('node:child_process')
const { createScaffold } = require('../create-scaffold.cjs')
const root = path.resolve(__dirname, '../..')

test('cold dev diagnostics can start without compiling the broken author component', t => {
  const directory = fs.mkdtempSync(path.join(testTempRoot(root), 'dev-bootstrap-'))
  const project = path.join(directory, 'broken author')
  createScaffold(project)
  fs.writeFileSync(path.join(project, 'src/App.vue'), '<script setup>const broken = </script>')
  const cli = path.join(project, 'native/cli.cjs')
  const result = spawnSync(process.execPath, ['-e', 'console.log(require(process.argv[1]).diagnosticGeneration())', cli], {
    cwd: directory, encoding: 'utf8', timeout: 30000,
  })
  assert.ifError(result.error)
  assert.equal(result.status, 0, `${result.stdout}${result.stderr}`)
  const output = result.stdout.trim()
  assert.ok(output.startsWith(path.join(project, 'target/build') + path.sep))
  const manifest = JSON.parse(fs.readFileSync(path.join(output, 'assets.manifest.json'), 'utf8'))
  const identity = JSON.parse(fs.readFileSync(path.join(output, 'dev.json'), 'utf8'))
  assert.ok(identity.sessionId)
  assert.equal(identity.revision, 1)
  assert.ok(manifest.assets.some(asset => asset.path === 'fonts/NotoSansSC-Regular.ttf'))
  assert.equal(fs.existsSync(path.join(project, 'target/current.txt')), false, 'diagnostic generation is not a successful author build')
  const check = spawnSync(path.join(project, 'native/crabpad-native.exe'), ['--root', output, '--check'], {
    cwd: directory, encoding: 'utf8', timeout: 30000,
  })
  assert.equal(check.status, 0, `${check.stdout}${check.stderr}`)
  t.diagnostic(`Cold diagnostic generation=${output}`)
})
