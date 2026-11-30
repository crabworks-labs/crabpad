'use strict'
const path = require('node:path')
const { NativeProject } = require('./project/scaffold-project.cjs')

const project = new NativeProject(path.resolve(__dirname, '..'))
const main = (mode, options) => project.main(mode, options)

module.exports = { main }
if (require.main === module) {
  main(process.argv[2], { dev: process.argv.includes('--dev') }).catch(error => {
    console.error(`native: FAIL ${error.stack || error}`)
    process.exitCode = 1
  })
}
