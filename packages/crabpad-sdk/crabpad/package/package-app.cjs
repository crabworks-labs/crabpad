#!/usr/bin/env node
'use strict'
const fs = require('node:fs')
const path = require('node:path')
const crypto = require('node:crypto')
const { spawnSync } = require('node:child_process')
const { resolveApplicationBuildPaths, assertPlainTree } = require('../lib/build-paths.cjs')
const { productVersion, portableArchiveName } = require('../lib/release-names.cjs')
const { copyAssetTree } = require('../../build/copy-assets.cjs')
const { cargoPackages } = require('../../export/cargo-licenses.cjs')
const { captureCargo, writeDistribution } = require('../../licenses/license-materials.cjs')
const { BUNDLES: PACKAGE_BUNDLES } = require('../../licenses/bundle-license-inputs.cjs')
const { jsPackages, declaredPackages } = require('../../licenses/audit-scaffold-licenses.cjs')

const ROOT = path.resolve(__dirname, '../../../..')
const BUNDLE_FILES = ['ui-bundle.cjs', 'app-bundle.cjs', 'chrome-bundle.cjs', 'app-full-bundle.cjs', 'vue-bundle.cjs']
// The embedded component tables are compiled from these npm packages (extract-naive.mjs).
const COMPONENT_INPUTS = Object.freeze(['naive-ui', 'vueuc', 'css-render', '@css-render/plugin-bem'])
const hash = bytes => crypto.createHash('sha256').update(bytes).digest('hex')

// Mainstream license inventory for the application package: the Cargo graph of the shipped
// executable plus the npm packages the shipped bundles really consumed (esbuild metafile from
// build-ui.cjs) and the component library the embedded tables come from. Written before the
// asset manifest so third-party/ is covered by it like every other packaged file.
function writeThirdParty({ source, buildId, runtime, cargoDirectory, metafile, root = ROOT, cargo, declaredInputs = COMPONENT_INPUTS }) {
  metafile = metafile || path.join(path.resolve(root, process.env.CARGO_TARGET_DIR || 'target'), 'ui-metafile.json')
  if (!fs.existsSync(metafile)) throw new Error(`UI bundle metafile is missing: ${metafile}; run build-ui.cjs first`)
  const metadata = validateLicenseMetafile(fs.readFileSync(metafile), source, buildId)
  if (path.relative(root, metadata.absWorkingDir)) throw new Error('UI license metafile repository mismatch')
  const nodeModules = path.join(root, 'ui', 'node_modules')
  const lockfile = path.join(root, 'ui', 'package-lock.json')
  const index = path.join(root, 'assets', 'licenses', 'sources.json')
  const javascript = [
    ...jsPackages(metadata, { root, lockfile, index }),
    ...(declaredInputs.length ? declaredPackages(declaredInputs, { root: nodeModules, index, lockfile,
      resolveFrom: name => require.resolve(name, { paths: [path.join(nodeModules, 'naive-ui')] }) }) : []),
  ]
  const applicationPackages = cargo || cargoPackages(root, 'crabpad')
  captureCargo({ packages: applicationPackages, runtime, directory: cargoDirectory })
  const application = applicationPackages.some(pkg => pkg.name === 'crabpad' && !pkg.source)
  return writeDistribution({ source, buildId, runtime, cargoDirectory, javascript,
    ...(application ? { approval: path.join(root, 'assets', 'licenses', 'crabpad-distribution-approval.json'),
      assetLicenseIndex: path.join(root, 'assets', 'licenses', 'asset-license-sources.json'), bundleMetadata: metadata } : {}) })
}

function validateLicenseMetafile(bytes, bundleDir, buildId) {
  let value
  try { value = JSON.parse(bytes.toString('utf8')) } catch { throw new Error('UI license metafile is invalid JSON') }
  if (!value || value.buildId !== buildId) throw new Error('UI license metafile generation mismatch')
  const keys = Object.keys(value).sort()
  if (JSON.stringify(keys) !== JSON.stringify(['absWorkingDir', 'buildId', 'bundleSha256', 'inputs'].sort())
      || !path.isAbsolute(value.absWorkingDir) || !value.inputs || typeof value.inputs !== 'object' || !Object.keys(value.inputs).length
      || !value.bundleSha256 || typeof value.bundleSha256 !== 'object') throw new Error('UI license metafile inputs/schema invalid')
  if (JSON.stringify(Object.keys(value.bundleSha256).sort()) !== JSON.stringify([...PACKAGE_BUNDLES].sort())) {
    throw new Error('UI license metafile packaged bundle set mismatch')
  }
  for (const name of PACKAGE_BUNDLES) {
    if (!/^[a-f0-9]{64}$/.test(value.bundleSha256[name] || '')
        || hash(fs.readFileSync(path.join(bundleDir, name))) !== value.bundleSha256[name]) {
      throw new Error(`UI license metafile ${name} hash mismatch`)
    }
  }
  return value
}

function validateBundles(bundleDir) {
  assertPlainTree(bundleDir)
  const entries = fs.readdirSync(bundleDir, { withFileTypes: true })
  const expected = [...BUNDLE_FILES, 'build-id.txt', 'assets.manifest.json'].sort()
  const actual = entries.map(entry => entry.name).sort()
  if (entries.some(entry => !entry.isFile() || entry.isSymbolicLink())
      || JSON.stringify(actual) !== JSON.stringify(expected)) {
    throw new Error(`Bundle directory is incomplete or contains unexpected files: ${bundleDir}`)
  }

  const buildId = fs.readFileSync(path.join(bundleDir, 'build-id.txt'), 'utf8').trim()
  let manifest
  try { manifest = JSON.parse(fs.readFileSync(path.join(bundleDir, 'assets.manifest.json'), 'utf8')) }
  catch (error) { throw new Error(`Bundle manifest is invalid: ${error.message}`) }
  if (!buildId || manifest.buildId !== buildId || !Array.isArray(manifest.assets)) {
    throw new Error(`Bundle manifest generation does not match build-id.txt: ${bundleDir}`)
  }

  const assets = new Map()
  for (const asset of manifest.assets) {
    if (!asset || typeof asset.path !== 'string' || path.basename(asset.path) !== asset.path
        || assets.has(asset.path) || !/^[a-f0-9]{64}$/i.test(asset.sha256)
        || !Number.isSafeInteger(asset.size) || asset.size < 1) {
      throw new Error(`Bundle manifest contains an invalid or duplicate asset entry: ${bundleDir}`)
    }
    assets.set(asset.path, asset)
  }
  const expectedAssets = [...BUNDLE_FILES, 'build-id.txt'].sort()
  if (JSON.stringify([...assets.keys()].sort()) !== JSON.stringify(expectedAssets)) {
    throw new Error(`Bundle manifest asset set is incomplete or unexpected: ${bundleDir}`)
  }
  for (const name of expectedAssets) {
    const bytes = fs.readFileSync(path.join(bundleDir, name))
    const asset = assets.get(name)
    if (asset.size !== bytes.length || asset.sha256.toLowerCase() !== hash(bytes)) {
      throw new Error(`Bundle asset does not match its manifest: ${name}`)
    }
    if (name.endsWith('.cjs')) {
      const banner = /^\/\*! crabpad-build-id: ([^*\r\n]+) \*\/\r?\n/.exec(bytes.toString('utf8'))
      if (banner?.[1] !== buildId) throw new Error(`Mixed bundle generation: ${name}; expected ${buildId}`)
    }
  }
  return buildId
}

function parseArgs(args) {
  let outDir = ''
  for (let i = 0; i < args.length; i++) {
    if (args[i] !== '--out-dir') throw new Error(`Unknown option: ${args[i]}`)
    if (i + 1 >= args.length || !args[i + 1] || args[i + 1].startsWith('--')) throw new Error('--out-dir requires a value')
    outDir = args[++i]
  }
  return { outDir }
}

function run(file, args, env) {
  const result = spawnSync(file, args, { cwd: ROOT, env, windowsHide: true, stdio: 'inherit' })
  if (result.error) throw new Error(`Could not start ${file}: ${result.error.message}`)
  if (result.status !== 0) throw new Error(`${path.basename(file)} ${args.join(' ')} failed (exit=${result.status ?? result.signal ?? 'unknown'})`)
}

function createArchive(archive, stagingRoot, entry, env) {
  const systemRoot = env.SystemRoot || env.WINDIR
  if (process.platform !== 'win32' || !systemRoot || !path.isAbsolute(systemRoot)) throw new Error('Windows system tar is required for application ZIP packaging')
  // Windows bsdtar supports ZIP; a Git Bash GNU tar on PATH does not.
  const tar = path.join(systemRoot, 'System32', 'tar.exe')
  run(tar, ['-a', '-c', '-f', archive, '-C', stagingRoot, entry], env)
  if (!fs.existsSync(archive) || fs.statSync(archive).size === 0) throw new Error(`Package archive was not created: ${archive}`)
  run(tar, ['-t', '-f', archive], env)
}

function copyTree(source, destination, shouldSkip) {
  return copyAssetTree(source, destination, { shouldSkip })
}

function validatePlugins(source) {
  if (!fs.existsSync(source)) throw new Error(`System plugin source is missing: ${source}`)
  const directories = fs.readdirSync(source, { withFileTypes: true }).filter(entry => entry.isDirectory())
  if (!directories.length) throw new Error(`System plugin source is empty: ${source}`)
  for (const entry of directories) {
    const directory = path.join(source, entry.name)
    const manifest = path.join(directory, 'plugin.json')
    if (!fs.existsSync(manifest)) throw new Error(`Plugin manifest is missing: ${manifest}`)
    let parsed
    try { parsed = JSON.parse(fs.readFileSync(manifest, 'utf8')) }
    catch (error) { throw new Error(`Plugin manifest is invalid JSON: ${manifest}: ${error.message}`) }
    if (parsed.id !== entry.name) throw new Error(`Plugin id does not match directory: ${manifest} (id=${parsed.id})`)
  }
  return directories.length
}

function removeExisting(target) {
  if (!fs.existsSync(target)) return
  const info = fs.lstatSync(target)
  if (info.isSymbolicLink() || !info.isFile() && !info.isDirectory()) throw new Error(`Refusing to replace non-ordinary output: ${target}`)
  if (info.isDirectory()) assertPlainTree(target)
  fs.rmSync(target, { recursive: info.isDirectory(), force: false })
  if (fs.existsSync(target)) throw new Error(`Could not remove previous package output: ${target}`)
}

function promotePackage(stagedOutput, stagedArchive, output, archive, { rename = fs.renameSync, remove = fs.rmSync } = {}) {
  const io = fs
  const outputDir = path.dirname(output)
  if (path.dirname(archive) !== outputDir
      || path.parse(stagedOutput).root.toLowerCase() !== path.parse(output).root.toLowerCase()
      || path.parse(stagedArchive).root.toLowerCase() !== path.parse(output).root.toLowerCase()) {
    throw new Error('Staged package and final outputs must stay on the same volume and distribution directory')
  }
  assertPlainTree(stagedOutput)
  assertPlainTree(path.dirname(stagedArchive))
  const archiveInfo = io.lstatSync(stagedArchive)
  if (archiveInfo.isSymbolicLink() || !archiveInfo.isFile() || archiveInfo.size === 0) {
    throw new Error(`Staged package archive is missing or invalid: ${stagedArchive}`)
  }
  for (const target of [output, archive]) {
    if (!io.existsSync(target)) continue
    const info = io.lstatSync(target)
    if (info.isSymbolicLink() || !info.isDirectory() && !info.isFile()) throw new Error(`Refusing to replace non-ordinary output: ${target}`)
    if (info.isDirectory()) assertPlainTree(target)
  }

  const backupOutput = `${output}.previous-${process.pid}`
  const backupArchive = `${archive}.previous-${process.pid}`
  if (io.existsSync(backupOutput) || io.existsSync(backupArchive)) throw new Error('Package promotion backup path already exists')
  let movedOutput = false
  let movedArchive = false
  let promotedOutput = false
  let promotedArchive = false
  try {
    if (io.existsSync(output)) { rename(output, backupOutput); movedOutput = true }
    if (io.existsSync(archive)) { rename(archive, backupArchive); movedArchive = true }
    rename(stagedOutput, output)
    promotedOutput = true
    rename(stagedArchive, archive)
    promotedArchive = true
  } catch (error) {
    const rollbackErrors = []
    const attempt = action => { try { action() } catch (rollbackError) { rollbackErrors.push(rollbackError) } }
    if (promotedArchive) attempt(() => fs.rmSync(archive, { force: false }))
    if (promotedOutput) attempt(() => fs.rmSync(output, { recursive: true, force: false }))
    if (movedArchive) attempt(() => rename(backupArchive, archive))
    if (movedOutput) attempt(() => rename(backupOutput, output))
    if (rollbackErrors.length) throw new AggregateError([error, ...rollbackErrors], `Package promotion failed and rollback was incomplete: ${error.message}`)
    throw error
  }
  const cleanupErrors = []
  if (movedOutput) {
    try { remove(backupOutput, { recursive: true, force: false }) }
    catch (error) { cleanupErrors.push({ file: backupOutput, error }) }
  }
  if (movedArchive) {
    try { remove(backupArchive, { force: false }) }
    catch (error) { cleanupErrors.push({ file: backupArchive, error }) }
  }
  if (cleanupErrors.length) {
    const error = new AggregateError(cleanupErrors.map(row => row.error),
      `Package was promoted, but previous-output cleanup failed: ${cleanupErrors.map(row => row.file).join(', ')}`)
    error.code = 'PACKAGE_PROMOTED_CLEANUP_FAILED'
    error.committed = true
    error.pendingCleanup = cleanupErrors.map(row => row.file)
    throw error
  }
}

function packageApp(options = {}) {
  const paths = resolveApplicationBuildPaths(ROOT, options.outDir || '', process.env)
  const env = {
    ...process.env,
    CARGO_TARGET_DIR: paths.target,
    TEMP: path.join(paths.target, 'tmp'),
    TMP: path.join(paths.target, 'tmp'),
    CRABPAD_TEST_TMP: path.join(paths.target, 'tmp'),
  }
  fs.mkdirSync(env.TEMP, { recursive: true })
  assertPlainTree(paths.distribution)
  const executable = path.join(paths.target, 'release', 'crabpad.exe')
  const tools = path.join(paths.target, 'release', 'crabpad-tools.exe')
  const fonts = path.join(ROOT, 'assets', 'fonts')
  const asr = path.join(ROOT, 'assets', 'asr', 'approved', 'v1')
  const plugins = path.join(ROOT, 'ui', 'public', 'plugins')
  if (!fs.existsSync(executable)) throw new Error(`Release executable is missing: ${executable}`)
  if (!fs.existsSync(tools)) throw new Error(`crabpad-tools is required for asset validation: ${tools}`)
  const buildId = validateBundles(paths.bundles)
  for (const name of ['fonts', 'asr']) {
    const source = name === 'fonts' ? fonts : asr
    if (!fs.existsSync(source)) throw new Error(`Required package asset directory is missing: ${source}`)
  }
  const pluginCount = validatePlugins(plugins)

  fs.mkdirSync(paths.distribution, { recursive: true })
  const output = paths.package
  const version = productVersion(paths.productManifest)
  const archiveName = portableArchiveName(version)
  const archive = path.join(paths.distribution, archiveName)
  const stagingRoot = path.join(paths.distribution, `.crabpad-app-staging-${process.pid}`)
  if (fs.existsSync(stagingRoot)) throw new Error(`Package staging path already exists: ${stagingRoot}`)
  fs.mkdirSync(stagingRoot)
  const stagedOutput = path.join(stagingRoot, path.basename(paths.package))
  const stagedArchive = path.join(stagingRoot, archiveName)
  const incomplete = path.join(stagingRoot, 'INCOMPLETE.txt')
  fs.writeFileSync(incomplete, 'Application package staging is incomplete.\n', { flag: 'wx' })
  const copiedBundles = []
  let languageCount = 0
  let committed = false
  try {
    fs.mkdirSync(stagedOutput)
    fs.copyFileSync(executable, path.join(stagedOutput, 'crabpad.exe'))
    for (const name of PACKAGE_BUNDLES) {
      fs.copyFileSync(path.join(paths.bundles, name), path.join(stagedOutput, name))
      copiedBundles.push(name)
    }

    run(tools, ['prepare-fonts', '--root', ROOT], env)
    copyTree(fonts, path.join(stagedOutput, 'fonts'))
    run(tools, ['asr-assets', '--asr-root', asr, '--root', ROOT], env)
    copyTree(asr, path.join(stagedOutput, 'asr'), (absolute, name, info) =>
      info.isDirectory() && (name === '.mimosa' || absolute.toLowerCase().endsWith(`${path.sep}model.int8.onnx.parts`)))

    copyTree(plugins, path.join(stagedOutput, 'plugins'))
    languageCount = countFiles(path.join(stagedOutput, 'plugins'), file => file.endsWith('.monarch.json'))
    const data = path.join(stagedOutput, 'Data')
    fs.mkdirSync(data, { recursive: true })
    fs.writeFileSync(path.join(data, 'portable.marker'), 'CrabPad portable (V-line test package)\n', 'ascii')
    const readmeTemplate = path.join(__dirname, 'templates', 'package-README.md')
    if (!fs.existsSync(readmeTemplate)) throw new Error(`Package README template is missing: ${readmeTemplate}`)
    fs.copyFileSync(readmeTemplate, path.join(stagedOutput, 'README.md'))
    const thirdParty = writeThirdParty({ source: stagedOutput, buildId, runtime: path.join(stagedOutput, 'crabpad.exe'),
      cargoDirectory: path.join(stagingRoot, 'cargo-licenses') })
    console.log(`third-party: ${thirdParty.packages.length} packages (${thirdParty.packages.filter(pkg => pkg.ecosystem === 'npm').length} npm), unresolved=${thirdParty.missing.length}`)

    const generatedAt = new Date().toISOString().replace(/\.\d{3}Z$/, 'Z')
    run(path.join(stagedOutput, 'crabpad.exe'), ['--write-manifest', stagedOutput, '--build-id', buildId, '--generated-at', generatedAt], env)
    const size = sumFiles(stagedOutput)
    createArchive(stagedArchive, stagingRoot, path.basename(paths.package), env)
    promotePackage(stagedOutput, stagedArchive, output, archive)
    committed = true
    try { fs.rmSync(stagingRoot, { recursive: true, force: false }) }
    catch (error) {
      error.code = 'PACKAGE_PROMOTED_CLEANUP_FAILED'
      error.committed = true
      error.pendingCleanup = [stagingRoot]
      throw error
    }
    console.log(`package: ${output} (${(size / 1024 / 1024).toFixed(1)} MB, plugins=${pluginCount}, monarch=${languageCount}, bundles=${copiedBundles.join(',')}) + zip -> ${archive}`)
    return { output, archive, version, size, pluginCount, languageCount, copiedBundles, buildId }
  } catch (error) {
    if (committed || error.committed) {
      try {
        if (fs.existsSync(stagingRoot)) fs.rmSync(stagingRoot, { recursive: true, force: false })
      } catch {
        error.pendingCleanup = [...new Set([...(error.pendingCleanup || []), stagingRoot])]
      }
    } else {
      try { fs.appendFileSync(incomplete, `FAILED: ${error.message}\n`) } catch { /* preserve the original failure */ }
    }
    throw error
  }
}

function countFiles(directory, predicate) {
  let count = 0
  for (const entry of fs.readdirSync(directory, { withFileTypes: true })) {
    const absolute = path.join(directory, entry.name)
    if (entry.isSymbolicLink()) throw new Error(`Linked package output is not allowed: ${absolute}`)
    if (entry.isDirectory()) count += countFiles(absolute, predicate)
    else if (predicate(absolute)) count++
  }
  return count
}

function sumFiles(directory) {
  let total = 0
  for (const entry of fs.readdirSync(directory, { withFileTypes: true })) {
    const absolute = path.join(directory, entry.name)
    if (entry.isDirectory()) total += sumFiles(absolute)
    else if (entry.isFile()) total += fs.statSync(absolute).size
  }
  return total
}

if (require.main === module) {
  try { packageApp(parseArgs(process.argv.slice(2))) }
  catch (error) { console.error(`package-app: ${error.message}`); process.exitCode = 1 }
}

module.exports = { parseArgs, copyTree, createArchive, promotePackage, validateBundles, validateLicenseMetafile, PACKAGE_BUNDLES, validatePlugins, packageApp, writeThirdParty }
