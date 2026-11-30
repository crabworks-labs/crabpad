// Seal freshly built bundles with the product's native manifest writer.
// Run after cargo build, before verify/package. Existing seals are never replaced.
const fs = require('node:fs')
const path = require('node:path')
const crypto = require('node:crypto')
const { spawnSync } = require('node:child_process')

const ROOT = path.resolve(__dirname, '../../../..')
const TARGET = path.resolve(ROOT, process.env.CARGO_TARGET_DIR || 'target')
const NAMES = ['ui-bundle.cjs', 'app-bundle.cjs', 'chrome-bundle.cjs', 'app-full-bundle.cjs', 'vue-bundle.cjs', 'build-id.txt'].sort()
const digest = bytes => crypto.createHash('sha256').update(bytes).digest('hex')

function snapshot(directory) {
  const entries = fs.readdirSync(directory, { withFileTypes: true })
  const files = entries.filter(entry => entry.name !== 'assets.manifest.json')
  if (files.some(entry => !entry.isFile() || entry.isSymbolicLink())
      || JSON.stringify(files.map(entry => entry.name).sort()) !== JSON.stringify(NAMES)) {
    throw new Error(`Missing required or unexpected bundle file: ${directory}`)
  }
  return files.map(entry => {
    const bytes = fs.readFileSync(path.join(directory, entry.name))
    if (!bytes.length) throw new Error(`Required nonempty bundle: ${entry.name}`)
    return { path: entry.name, size: bytes.length, sha256: digest(bytes), bytes }
  }).sort((a, b) => a.path.localeCompare(b.path))
}

function sealBundles({ bundleDir = path.join(TARGET, 'bundles'), exe = path.join(TARGET, 'release/crabpad.exe') } = {}) {
  bundleDir = path.resolve(bundleDir)
  const manifestFile = path.join(bundleDir, 'assets.manifest.json')
  if (fs.existsSync(manifestFile)) throw new Error(`Manifest already exists; refusing overwrite: ${manifestFile}; use a clean build`)
  if (!fs.lstatSync(bundleDir).isDirectory() || fs.lstatSync(bundleDir).isSymbolicLink()) {
    throw new Error(`Required plain bundle directory: ${bundleDir}`)
  }
  const before = snapshot(bundleDir)
  const buildId = before.find(entry => entry.path === 'build-id.txt').bytes.toString('utf8').trim()
  if (!/^[a-zA-Z0-9][a-zA-Z0-9+._-]{0,199}$/.test(buildId)) throw new Error('Invalid bundle build ID')
  for (const entry of before.filter(entry => entry.path.endsWith('.cjs'))) {
    const banner = /^\/\*! crabpad-build-id: ([^*\r\n]+) \*\/\r?\n/.exec(entry.bytes.toString('utf8'))
    if (banner?.[1] !== buildId) throw new Error(`Mixed bundle generation: ${entry.path}; expected build ID ${buildId}`)
  }
  const generatedAt = new Date().toISOString()
  const result = spawnSync(exe, ['--write-manifest', bundleDir, '--build-id', buildId, '--generated-at', generatedAt], {
    cwd: ROOT, windowsHide: true, encoding: 'utf8', timeout: 120000, maxBuffer: 4 * 1024 * 1024,
  })
  const output = `${result.stdout || ''}${result.stderr || ''}`
  if (result.error || result.status !== 0) throw new Error(`Native manifest writer exit=${result.status}: ${result.error?.message || output}`)
  const manifest = JSON.parse(fs.readFileSync(manifestFile, 'utf8'))
  const rows = entries => entries.map(({ path, size, sha256 }) => ({ path, size, sha256 })).sort((a, b) => a.path.localeCompare(b.path))
  const expected = JSON.stringify(rows(before))
  if (manifest.buildId !== buildId || manifest.generatedAt !== generatedAt
      || JSON.stringify(rows(manifest.assets)) !== expected || JSON.stringify(rows(snapshot(bundleDir))) !== expected) {
    throw new Error(`Bundle manifest/input mismatch: ${manifestFile}; failed evidence retained`)
  }
  return { buildId, files: before.length, output }
}

module.exports = { sealBundles }
if (require.main === module) {
  try {
    if (process.argv.length !== 2) throw new Error('Usage: node packages/crabpad-sdk/crabpad/build/seal-bundles.cjs')
    const result = sealBundles()
    process.stdout.write(result.output)
    console.log(`bundle-seal: PASS build=${result.buildId} files=${result.files}`)
  } catch (error) {
    console.error(`bundle-seal: FAIL ${error.message}`)
    process.exitCode = 1
  }
}
