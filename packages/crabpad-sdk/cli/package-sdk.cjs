'use strict'
const fs = require('node:fs')
const path = require('node:path')
const { createScaffold } = require('../export/create-scaffold.cjs')
const SDK = path.resolve(__dirname, '..')
const { inventoryStarter } = require(path.join(SDK, 'cli/starter.cjs'))

function packageSdk(output) {
  const directory = path.resolve(output)
  const relative = path.relative(path.dirname(SDK), directory)
  if (relative === '' || (relative !== '..' && !relative.startsWith(`..${path.sep}`) && !path.isAbsolute(relative))) {
    throw new Error('Candidate exports must be outside packages. Use npm run sdk:build for the verified SDK.')
  }
  if (fs.existsSync(directory)) throw new Error(`Output already exists; refusing overwrite: ${directory}`)
  fs.mkdirSync(path.dirname(directory), { recursive: true })
  fs.mkdirSync(directory)
  const marker = path.join(directory, 'INCOMPLETE.txt')
  fs.writeFileSync(marker, 'SDK export incomplete\n', { flag: 'wx' })
  const seed = createScaffold(path.join(directory, 'starter'))
  const files = inventoryStarter(seed)
  fs.writeFileSync(path.join(directory, 'starter.manifest.json'), JSON.stringify({ version: 1, files }, null, 2) + '\n', { flag: 'wx' })
  for (const file of ['cli/crabpad-sdk.cjs', 'cli/starter.cjs', 'package.json', 'README.md']) {
    const to = path.join(directory, file)
    fs.mkdirSync(path.dirname(to), { recursive: true })
    fs.copyFileSync(path.join(SDK, file), to, fs.constants.COPYFILE_EXCL)
  }
  fs.unlinkSync(marker)
  return directory
}

if (require.main === module) {
  try {
    if (process.argv.length !== 3) throw new Error('Usage: node packages/crabpad-sdk/cli/package-sdk.cjs <new-directory>')
    console.log(`sdk: CANDIDATE_ONLY ${packageSdk(process.argv[2])}`)
  } catch (error) {
    console.error(`sdk: FAIL ${error.message}`)
    process.exitCode = 1
  }
}
