'use strict'

const fs = require('node:fs')
const path = require('node:path')
const Module = require('node:module')

const AUTHOR_CONFIG = 'crabpad.config.cjs'
const LEGACY_CONFIG = 'native.config.json'
const INVALID_ENTRY = 'Invalid author entry'

function loadConfig(configFile, read) {
  const source = String(read(configFile))
  if (path.extname(configFile).toLowerCase() === '.json') return JSON.parse(source)

  const loaded = new Module(configFile, module)
  loaded.filename = configFile
  loaded.paths = Module._nodeModulePaths(path.dirname(configFile))
  loaded._compile(source, configFile)
  return loaded.exports
}

function resolveEntry(root, entry) {
  if (typeof entry !== 'string' || !entry.trim() || entry !== entry.trim()
    || entry.includes('\0') || path.isAbsolute(entry) || path.win32.isAbsolute(entry)
    || /^[a-z]:/i.test(entry)
    || entry.split(/[\\/]/).includes('..')) throw new Error(INVALID_ENTRY)

  const extension = path.extname(entry).toLowerCase()
  if (extension !== '.vue' && extension !== '.js') throw new Error(INVALID_ENTRY)

  const entryFile = path.resolve(root, entry)
  const relative = path.relative(root, entryFile)
  if (!relative || relative === '..' || relative.startsWith(`..${path.sep}`) || path.isAbsolute(relative)) {
    throw new Error(INVALID_ENTRY)
  }

  let stat
  try { stat = fs.lstatSync(entryFile) }
  catch { throw new Error(`${INVALID_ENTRY}: file not found: ${entry}`) }
  if (!stat.isFile() || stat.isSymbolicLink()) throw new Error(`${INVALID_ENTRY}: expected a regular .vue or .js file: ${entry}`)

  const realRoot = fs.realpathSync(root)
  const realEntry = fs.realpathSync(entryFile)
  const realRelative = path.relative(realRoot, realEntry)
  if (!realRelative || realRelative === '..' || realRelative.startsWith(`..${path.sep}`) || path.isAbsolute(realRelative)) {
    throw new Error(INVALID_ENTRY)
  }
  return entryFile
}

function loadProjectConfig(projectRoot, { read = file => fs.readFileSync(file, 'utf8') } = {}) {
  const root = path.resolve(projectRoot)
  const configFile = [AUTHOR_CONFIG, LEGACY_CONFIG]
    .map(name => path.join(root, name))
    .find(file => fs.existsSync(file))
  if (!configFile) throw new Error(`Missing project config: ${AUTHOR_CONFIG}`)

  const config = loadConfig(configFile, read)
  if (!config || typeof config !== 'object' || Array.isArray(config)) {
    throw new Error(`Invalid project config: ${path.basename(configFile)} must export an object`)
  }

  return { config, configFile, entryFile: resolveEntry(root, config.entry) }
}

module.exports = { loadProjectConfig }
