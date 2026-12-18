#!/usr/bin/env node
'use strict'
const fs = require('node:fs')
const path = require('node:path')
const { initProject } = require('./starter.cjs')

function parseInitArgs(args, usage) {
  let directory = null
  let template = 'blank'
  for (let i = 0; i < args.length; i++) {
    const arg = args[i]
    if (arg === '--template' || arg === '-t') {
      const value = args[++i]
      if (!value) throw new Error(usage)
      template = value
    } else if (arg.startsWith('--template=')) {
      template = arg.slice('--template='.length)
      if (!template) throw new Error(usage)
    } else if (arg.startsWith('-')) {
      throw new Error(usage)
    } else if (directory === null) {
      directory = arg
    } else {
      throw new Error(usage)
    }
  }
  if (!directory) throw new Error(usage)
  return { directory, template }
}

async function main([mode, ...args]) {
  const usage = 'Usage: crabpad-sdk init <directory> [--template blank|desktop-shell] | dev | test | build | run | package | bundle'
  if (mode !== 'init' && (!['dev', 'test', 'build', 'run', 'package', 'bundle'].includes(mode) || args.length)) {
    throw new Error(usage)
  }
  const sdk = path.resolve(__dirname, '..')
  if (fs.existsSync(path.join(sdk, 'INCOMPLETE.txt'))) throw new Error('SDK kit is incomplete; export it again')
  if (mode === 'init') {
    const { directory, template } = parseInitArgs(args, usage)
    console.log(`starter: created ${initProject(sdk, directory, { template })}`)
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
