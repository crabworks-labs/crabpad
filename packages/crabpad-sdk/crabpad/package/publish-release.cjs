#!/usr/bin/env node
'use strict'
// Moves the finished deliverables (portable zip, Setup exe) into <target>/release/ next to the
// staged executables and writes SHA256SUMS.txt. This is a move of already-verified files, not a
// distribution directory: package output itself must never live under release/ (build-paths.cjs)
// because package-app.cjs copies out of release/.
const fs = require('node:fs')
const path = require('node:path')
const crypto = require('node:crypto')
const { resolveApplicationBuildPaths, assertPlainTree } = require('../lib/build-paths.cjs')
const { productVersion, portableArchiveName, installerFileName } = require('../lib/release-names.cjs')

const ROOT = path.resolve(__dirname, '../../../..')
const CHECKSUMS = 'SHA256SUMS.txt'
// Only these names are ever removed from release/; executables, directories and anything else stay.
// The pre-rename CrabPad-VLine-*/crabpad-vline names are owned as well, so a release/ from before
// the rename is cleaned up instead of leaving two generations of deliverables side by side.
const OWNED = [
  /^crabpad-app-v.+\.zip$/, /^crabpad-app-v.+\.exe$/, /^SHA256SUMS\.txt$/,
  /^CrabPad-VLine-.*-portable\.zip$/, /^CrabPad-VLine-Setup-.*\.exe$/, /^crabpad-vline\.zip$/,
]

const sha256 = (io, file) => crypto.createHash('sha256').update(io.readFileSync(file)).digest('hex')

function parseArgs(args) {
  let outDir = ''
  let installer = true
  for (let i = 0; i < args.length; i++) {
    if (args[i] === '--no-installer') { installer = false; continue }
    if (args[i] !== '--out-dir') throw new Error(`Unknown option: ${args[i]}`)
    if (i + 1 >= args.length || !args[i + 1] || args[i + 1].startsWith('--')) throw new Error('--out-dir requires a value')
    outDir = args[++i]
  }
  return { outDir, installer }
}

function publishRelease({ paths, version, buildId, installer = true, io = fs }) {
  const release = paths.deliverables
  if (!io.existsSync(path.join(release, 'crabpad.exe'))) {
    throw new Error(`Release directory has no staged crabpad.exe; refusing to publish into ${release}`)
  }
  assertPlainTree(release)
  const items = [{ source: path.join(paths.distribution, portableArchiveName(version)) }]
  if (installer) items.push({ source: path.join(paths.installer, installerFileName(version)) })
  for (const item of items) item.name = path.basename(item.source)
  // Verify every source before touching release/, so a missing or empty deliverable leaves the
  // previous release/ exactly as it was.
  const planned = items.map(item => {
    const info = io.lstatSync(item.source, { throwIfNoEntry: false })
    if (!info?.isFile() || info.isSymbolicLink() || info.size === 0) {
      throw new Error(`Deliverable is missing, linked or empty: ${item.source}`)
    }
    if (path.parse(item.source).root.toLowerCase() !== path.parse(release).root.toLowerCase()) {
      throw new Error(`Deliverable and release directory must stay on the same volume: ${item.source}`)
    }
    return { ...item, size: info.size, sha256: sha256(io, item.source) }
  })
  const removed = []
  for (const name of io.readdirSync(release)) {
    const file = path.join(release, name)
    const info = io.lstatSync(file)
    if (info.isFile() && !info.isSymbolicLink() && OWNED.some(pattern => pattern.test(name))) {
      io.rmSync(file)
      removed.push(name)
    }
  }
  for (const item of planned) io.renameSync(item.source, path.join(release, item.name))
  for (const item of planned) {
    const published = path.join(release, item.name)
    if (io.statSync(published).size !== item.size || sha256(io, published) !== item.sha256) {
      throw new Error(`Published deliverable does not match the bytes it was verified from: ${published}`)
    }
  }
  const list = path.join(release, CHECKSUMS)
  const staging = `${list}.staging-${process.pid}`
  const lines = [
    '# CrabPad release checksums (sha256)',
    `# version: ${version}`,
    `# build-id: ${buildId}`,
    `# generated-at: ${new Date().toISOString().replace(/\.\d{3}Z$/, 'Z')}`,
    ...planned.map(item => `${item.sha256}  ${item.name}`),
  ]
  io.writeFileSync(staging, lines.join('\n') + '\n', { flag: 'wx' })
  io.renameSync(staging, list)
  if (installer && io.existsSync(paths.installer) && io.readdirSync(paths.installer).length === 0) io.rmdirSync(paths.installer)
  console.log(`publish: ${release}`)
  for (const item of planned) console.log(`  ${item.name}  ${(item.size / 1048576).toFixed(1)} MB  sha256=${item.sha256.slice(0, 16)}…`)
  console.log(`  ${CHECKSUMS}`)
  if (removed.length) console.log(`  replaced: ${removed.join(', ')}`)
  return { release, files: planned.map(({ name, size, sha256: digest }) => ({ name, size, sha256: digest })), checksums: list }
}

if (require.main === module) {
  try {
    const options = parseArgs(process.argv.slice(2))
    const paths = resolveApplicationBuildPaths(ROOT, options.outDir || '', process.env)
    const buildIdFile = path.join(paths.bundles, 'build-id.txt')
    if (!fs.existsSync(buildIdFile)) throw new Error(`Bundle build id is missing: ${buildIdFile}`)
    publishRelease({
      paths,
      version: productVersion(paths.productManifest),
      buildId: fs.readFileSync(buildIdFile, 'utf8').trim(),
      installer: options.installer,
    })
  } catch (error) { console.error(`publish-release: ${error.message}`); process.exitCode = 1 }
}

module.exports = { parseArgs, publishRelease, CHECKSUMS }
