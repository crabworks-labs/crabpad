'use strict'
const fs = require('node:fs')
const path = require('node:path')

function copyAssetTree(source, destination, { shouldSkip = () => false, verified = false } = {}) {
  function copyDirectory(from, to) {
    fs.mkdirSync(to, { recursive: true })
    for (const name of fs.readdirSync(from)) {
      const input = path.join(from, name)
      const output = path.join(to, name)
      const entry = fs.lstatSync(input)
      if (entry.isSymbolicLink()) throw new Error(`Refusing to package linked asset: ${input}`)
      if (shouldSkip(input, name, entry)) continue
      if (entry.isDirectory()) copyDirectory(input, output)
      else if (entry.isFile()) {
        fs.copyFileSync(input, output, verified ? fs.constants.COPYFILE_EXCL : 0)
        if (verified && !fs.readFileSync(input).equals(fs.readFileSync(output))) {
          throw new Error(`Resource copy mismatch: ${output}`)
        }
      } else throw new Error(`Refusing to package non-regular asset: ${input}`)
    }
  }
  if (!fs.lstatSync(source).isDirectory()) throw new Error(`Expected an ordinary source directory: ${source}`)
  copyDirectory(source, destination)
}

module.exports = { copyAssetTree }
