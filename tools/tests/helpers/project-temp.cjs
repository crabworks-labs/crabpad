'use strict'
const fs = require('node:fs')
const path = require('node:path')

function selectedTarget(projectRoot, env = process.env) {
  return path.resolve(projectRoot, env.CARGO_TARGET_DIR || 'target')
}

function testTempRoot(projectRoot, env = process.env) {
  const directory = path.join(selectedTarget(projectRoot, env), 'tmp')
  fs.mkdirSync(directory, { recursive: true })
  return directory
}

module.exports = { selectedTarget, testTempRoot }