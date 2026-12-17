'use strict'
const fs = require('node:fs')
const path = require('node:path')
const { createHash } = require('node:crypto')
const { inventoryStarter } = require('./cli/starter.cjs')
const { assertPlainTree } = require('./crabpad/lib/build-paths.cjs')

const MANIFEST = 'sdk.manifest.json'
const PRODUCT_FILES = Object.freeze(['crabpad.exe', 'crabpad-tools.exe'])
const INPUTS = [
  'Cargo.toml', 'Cargo.lock', '.cargo', 'backend',
  'assets/crabpad.rc', 'assets/crabpad.ico', 'assets/icons', 'assets/fonts', 'assets/licenses',
  // The Rust workspace tests compile and load the real product UI at runtime.
  'crabpad.js', 'ui/package.json', 'ui/package-lock.json', 'ui/native', 'ui/src',
  'packages/crabpad-sdk/tests/crabpad/helpers/log-view-bundle.cjs',
  // Rust embeds the plugin grammars. Include the plugin tree to cover new inputs.
  'ui/public/plugins', 'packages/crabpad-sdk',
]

const hash = bytes => createHash('sha256').update(bytes).digest('hex')
const platform = () => `${process.platform}-${process.arch}`
const artifactDirectory = root => path.join(root, 'packages', '.artifacts', 'crabpad-sdk')

function sourceIdentity(root, inputs = INPUTS) {
  const files = []
  for (const input of inputs) {
    const file = path.join(root, input)
    const info = fs.lstatSync(file)
    if (info.isFile()) files.push({ path: input, sha256: hash(fs.readFileSync(file)) })
    else if (info.isDirectory()) {
      for (const entry of inventoryStarter(file)) {
        const name = `${input}/${entry.path}`
        if (!name.startsWith('packages/crabpad-sdk/tests/crabpad/')) files.push({ ...entry, path: name })
      }
    } else throw new Error(`SDK source input must be a plain file or directory: ${file}`)
  }
  return hash(JSON.stringify(files))
}

function payload(directory) {
  return inventoryStarter(directory).filter(file => file.path !== MANIFEST)
}

function writeReceipt(directory, identity) {
  const files = payload(directory)
  fs.writeFileSync(path.join(directory, MANIFEST), JSON.stringify({ version: 1, platform: platform(), identity, files }, null, 2) + '\n', { flag: 'wx' })
}

function loadArtifact(directory, identity) {
  try {
    assertPlainTree(directory)
    const receipt = path.join(directory, MANIFEST)
    if (!fs.lstatSync(receipt, { throwIfNoEntry: false })?.isFile()) throw new Error('verified SDK receipt is missing')
    const manifest = JSON.parse(fs.readFileSync(receipt, 'utf8'))
    if (manifest.version !== 1 || manifest.platform !== platform()) throw new Error('SDK receipt version or platform mismatch')
    if (manifest.identity !== identity) throw new Error('SDK artifact is stale (source inputs changed)')
    const files = payload(directory)
    if (JSON.stringify(files) !== JSON.stringify(manifest.files) ||
        PRODUCT_FILES.some(name => !files.some(file => file.path === `crabpad/${name}`))) {
      throw new Error('SDK payload integrity mismatch')
    }
    return { directory, files }
  } catch (error) {
    throw new Error(`SDK unavailable at ${directory}: ${error.message}. Rebuild with npm run sdk:build.`, { cause: error })
  }
}

function stageProduct(artifact, target) {
  const release = path.join(target, 'release')
  fs.mkdirSync(release, { recursive: true })
  for (const name of PRODUCT_FILES) {
    const entry = artifact.files.find(file => file.path === `crabpad/${name}`)
    const source = path.join(artifact.directory, entry.path)
    const bytes = fs.readFileSync(source)
    if (hash(bytes) !== entry.sha256) throw new Error(`SDK payload integrity mismatch during copy: ${name}`)
    fs.writeFileSync(path.join(release, name), bytes, { flag: 'wx' })
  }
}

function publishArtifact(root, seed, release, identity, beforeCommit) {
  const destination = artifactDirectory(root)
  const parent = path.dirname(destination)
  assertPlainTree(destination)
  fs.mkdirSync(parent, { recursive: true })
  // The publication transaction lives alongside the destination for atomic renames,
  // even when the selected Cargo target is on a different volume.
  const transaction = path.join(parent, '.sdk-publish')
  const previous = path.join(transaction, 'previous')
  const staged = path.join(transaction, 'ready')
  // Caller holds the workspace build lock. Recover an interrupted replacement.
  if (fs.lstatSync(transaction, { throwIfNoEntry: false })) {
    assertPlainTree(transaction)
    if (!fs.existsSync(destination) && fs.existsSync(previous)) fs.renameSync(previous, destination)
    fs.rmSync(transaction, { recursive: true })
  }
  fs.mkdirSync(transaction)
  try {
    fs.cpSync(seed, staged, { recursive: true, errorOnExist: true, force: false })
    const product = path.join(staged, 'crabpad')
    fs.mkdirSync(product)
    for (const name of PRODUCT_FILES) fs.copyFileSync(path.join(release, name), path.join(product, name), fs.constants.COPYFILE_EXCL)
    writeReceipt(staged, identity)
    loadArtifact(staged, identity)
    beforeCommit()
    if (fs.existsSync(destination)) fs.renameSync(destination, previous)
    try {
      fs.renameSync(staged, destination)
    } catch (error) {
      if (fs.existsSync(previous)) fs.renameSync(previous, destination)
      throw error
    }
  } finally {
    // Preserve a previous verified SDK if the rollback itself failed.
    if (!fs.existsSync(previous) || fs.existsSync(destination)) {
      assertPlainTree(transaction)
      fs.rmSync(transaction, { recursive: true })
    }
  }
  return destination
}

module.exports = { artifactDirectory, sourceIdentity, writeReceipt, loadArtifact, stageProduct, publishArtifact, PRODUCT_FILES, INPUTS }
