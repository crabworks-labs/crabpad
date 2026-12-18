'use strict'
const test = require('node:test')
const assert = require('node:assert/strict')
const fs = require('node:fs')
const path = require('node:path')
const { spawnSync } = require('node:child_process')
const { testTempRoot } = require('../helpers/project-temp.cjs')
const { withResourceLockSync } = require('../../testing/resource-lock.cjs')
const { createScaffold } = require('../../export/create-scaffold.cjs')

const root = path.resolve(__dirname, '../../../..')

test('desktop-shell template initializes via SDK CLI, detects tampering, builds and passes native check', t => {
  const parent = fs.mkdtempSync(path.join(testTempRoot(root), 'desktop-shell-'))
  t.after(() => fs.rmSync(parent, { recursive: true, force: true }))

  const sdk = path.join(parent, 'sdk-kit')
  const kit = spawnSync(process.execPath, [path.join(root, 'packages/crabpad-sdk/cli/package-sdk.cjs'), sdk], {
    cwd: parent, encoding: 'utf8', timeout: 120000, windowsHide: true,
  })
  assert.ifError(kit.error)
  assert.equal(kit.status, 0, kit.stdout + kit.stderr)

  const cli = path.join(sdk, 'cli/crabpad-sdk.cjs')
  const overlayFile = path.join(sdk, 'templates/desktop-shell/crabpad.config.cjs')
  const originalOverlay = fs.readFileSync(overlayFile)
  fs.appendFileSync(overlayFile, '\n// tampered\n')
  const tamperedProject = path.join(parent, 'tampered')
  const badInit = spawnSync(process.execPath, [cli, 'init', tamperedProject, '--template', 'desktop-shell'], {
    cwd: parent, encoding: 'utf8', timeout: 60000, windowsHide: true,
  })
  assert.notEqual(badInit.status, 0)
  assert.match(badInit.stderr, /SDK starter template changed/)
  assert.equal(fs.existsSync(tamperedProject), false)
  fs.writeFileSync(overlayFile, originalOverlay)

  const project = path.join(parent, 'shell-app')
  const init = spawnSync(process.execPath, [cli, 'init', project, '--template', 'desktop-shell'], {
    cwd: parent, encoding: 'utf8', timeout: 60000, windowsHide: true,
  })
  assert.ifError(init.error)
  assert.equal(init.status, 0, init.stdout + init.stderr)

  const cfg = require(path.join(project, 'crabpad.config.cjs'))
  assert.equal(cfg.window.decorations, false)
  assert.equal(cfg.window.center, true)
  assert.equal(cfg.app.identifier, 'com.example.crabpad-desktop')

  // Attach a valid 1x1 RGBA PNG window icon to verify build staging, native PNG decode, and packaging manifest.
  const png1x1 = Buffer.from(
    'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==',
    'base64',
  )
  fs.writeFileSync(path.join(project, 'src/app-icon.png'), png1x1)
  fs.writeFileSync(
    path.join(project, 'crabpad.config.cjs'),
    fs.readFileSync(path.join(project, 'crabpad.config.cjs'), 'utf8').replace(
      'center: true,',
      "center: true,\n    icon: 'src/app-icon.png',",
    ).replace(
      "reducedMotion: 'system',",
      "reducedMotion: 'system',\n  capabilities: ['window', 'windows', 'events', 'app', 'store', 'clipboard', 'dialog', 'shell'],\n  bundle: { binaryName: 'crabpad-demo', publisher: 'CrabPad Labs' },",
    ),
  )

  const bundled = withResourceLockSync('gpu-renderer', () => spawnSync(
    process.execPath,
    [cli, 'bundle'],
    {
      cwd: project, encoding: 'utf8', timeout: 180000, windowsHide: true,
      env: { ...process.env, CRABPAD_NODE_MODULES: path.join(root, 'ui/node_modules') },
    },
  ))
  assert.ifError(bundled.error)
  assert.equal(bundled.status, 0, bundled.stdout + bundled.stderr)
  assert.match(bundled.stdout, /# pass 2[\s\S]*build: PASS[\s\S]*package: CANDIDATE_ONLY[\s\S]*bundle: CANDIDATE_ONLY/)

  const generation = fs.readFileSync(path.join(project, 'target/current.txt'), 'utf8').trim()
  const builtDir = path.join(project, 'target/build', generation)
  assert.ok(fs.existsSync(path.join(builtDir, 'window-icon.png')), 'configured window icon must be staged in build generation')
  assert.equal(JSON.parse(fs.readFileSync(path.join(builtDir, 'native.config.json'), 'utf8')).window.icon, 'window-icon.png')

  const bundleDir = path.join(project, 'target/bundle', generation)
  const bundleManifest = JSON.parse(fs.readFileSync(path.join(bundleDir, 'bundle.manifest.json'), 'utf8'))
  assert.equal(bundleManifest.app.binaryName, 'crabpad-demo')
  assert.equal(bundleManifest.app.identifier, 'com.example.crabpad-desktop')
  const iss = fs.readFileSync(path.join(bundleDir, bundleManifest.targets['windows-inno'].script), 'utf8')
  assert.match(iss, /^Compression=lzma2\/fast$/m)
  assert.match(iss, /^SolidCompression=no$/m)
  assert.match(iss, /DestName: "crabpad-demo\.exe"/)
  const plist = fs.readFileSync(path.join(bundleDir, bundleManifest.targets['macos-app'].infoPlist), 'utf8')
  assert.match(plist, /<string>com\.example\.crabpad-desktop<\/string>/)
  assert.match(plist, /<string>crabpad-demo<\/string>/)
  const desktop = fs.readFileSync(path.join(bundleDir, bundleManifest.targets['linux-appimage'].desktopEntry), 'utf8')
  assert.match(desktop, /^Exec=crabpad-demo$/m)
  assert.match(desktop, /^StartupWMClass=com\.example\.crabpad-desktop$/m)
})

test('createScaffold rejects unknown template names and keeps default template minimal', t => {
  const parent = fs.mkdtempSync(path.join(testTempRoot(root), 'desktop-shell-blank-'))
  t.after(() => fs.rmSync(parent, { recursive: true, force: true }))
  assert.throws(() => createScaffold(path.join(parent, 'bad'), { template: 'unknown-shell' }), /Unsupported starter template/)
  const blank = path.join(parent, 'blank-app')
  createScaffold(blank)
  const vue = fs.readFileSync(path.join(blank, 'src/crabpad.vue'), 'utf8')
  assert.doesNotMatch(vue, /AppTitleBar|useWindow/)
})
