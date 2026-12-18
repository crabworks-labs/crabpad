'use strict'
const fs = require('node:fs')
const path = require('node:path')
const { createScaffold } = require('../export/create-scaffold.cjs')
const { resolveSdkBuildPaths } = require('../crabpad/lib/build-paths.cjs')
const SDK = path.resolve(__dirname, '..')
const ROOT = path.resolve(__dirname, '../../..')
const { inventoryStarter } = require(path.join(SDK, 'cli/starter.cjs'))

function inside(parent, candidate) {
  const relative = path.relative(parent, candidate)
  return relative !== '' && relative !== '..' && !relative.startsWith(`..${path.sep}`) && !path.isAbsolute(relative)
}

// Candidate exports never pollute the packages source tree. The only place they may
// occupy under packages is the SDK build workspace: sdk:build seeds its export in
// <sdk target>/tmp and the SDK suite keeps its fixtures there, and every sdk:build
// clears that workspace first.
function assertCandidateOutput(output, env = process.env) {
  const directory = path.resolve(output)
  const workspace = resolveSdkBuildPaths(ROOT, env).target
  if (inside(path.dirname(SDK), directory) && !inside(workspace, directory)) {
    throw new Error(`Candidate exports must be outside packages except inside the SDK build workspace ${workspace}. Use npm run sdk:build for the verified SDK.`)
  }
  return directory
}

function packageSdk(output, env = process.env) {
  const directory = assertCandidateOutput(output, env)
  if (fs.existsSync(directory)) throw new Error(`Output already exists; refusing overwrite: ${directory}`)
  fs.mkdirSync(path.dirname(directory), { recursive: true })
  fs.mkdirSync(directory)
  const marker = path.join(directory, 'INCOMPLETE.txt')
  fs.writeFileSync(marker, 'SDK export incomplete\n', { flag: 'wx' })
  const seed = createScaffold(path.join(directory, 'starter'))
  const files = inventoryStarter(seed)
  const templates = {}
  const overlaySrc = path.join(SDK, 'templates/desktop-shell')
  if (fs.existsSync(overlaySrc)) {
    const overlayDst = path.join(directory, 'templates/desktop-shell')
    fs.cpSync(overlaySrc, overlayDst, { recursive: true, errorOnExist: true, force: false })
    templates['desktop-shell'] = inventoryStarter(overlayDst)
  }
  fs.writeFileSync(path.join(directory, 'starter.manifest.json'), JSON.stringify({ version: 1, files, templates }, null, 2) + '\n', { flag: 'wx' })
  for (const file of ['cli/crabpad-sdk.cjs', 'cli/starter.cjs', 'package.json', 'README.md']) {
    const to = path.join(directory, file)
    fs.mkdirSync(path.dirname(to), { recursive: true })
    fs.copyFileSync(path.join(SDK, file), to, fs.constants.COPYFILE_EXCL)
  }
  fs.unlinkSync(marker)
  return directory
}

module.exports = { packageSdk, assertCandidateOutput }

if (require.main === module) {
  try {
    if (process.argv.length !== 3) throw new Error('Usage: node packages/crabpad-sdk/cli/package-sdk.cjs <new-directory>')
    console.log(`sdk: CANDIDATE_ONLY ${packageSdk(process.argv[2])}`)
  } catch (error) {
    console.error(`sdk: FAIL ${error.message}`)
    process.exitCode = 1
  }
}
