#!/usr/bin/env node
'use strict'
const fs = require('node:fs')
const path = require('node:path')
const { initProject } = require('./starter.cjs')

async function main([mode, ...args]) {
  const usage = 'Usage: crabpad-sdk init <directory> | dev | test | build | run | package'
  if (mode === 'init' ? args.length !== 1 : (!['dev', 'test', 'build', 'run', 'package'].includes(mode) || args.length)) {
    throw new Error(usage)
  }
  const sdk = path.resolve(__dirname, '..')
  if (fs.existsSync(path.join(sdk, 'INCOMPLETE.txt'))) throw new Error('SDK kit is incomplete; export it again')
  if (mode === 'init') {
    console.log(`starter: created ${initProject(sdk, args[0])}`)
    return
  }
  const root = process.cwd()
  if (fs.existsSync(path.join(root, 'INCOMPLETE.txt'))) throw new Error('STARTER_INCOMPLETE: finish creating the project before running commands')
  const project = path.join(root, 'native', 'cli.cjs')
  if (!fs.existsSync(project)) throw new Error(`Not a native Vue starter project: ${root}`)
  await require(project).main(mode)
}

if (require.main === module) {
  main(process.argv.slice(2)).catch(error => {
    console.error(`crabpad-sdk: FAIL ${error.stack || error}`)
    process.exitCode = 1
  })
}
