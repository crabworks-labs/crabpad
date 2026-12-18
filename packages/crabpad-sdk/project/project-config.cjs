'use strict'

const fs = require('node:fs')
const path = require('node:path')
const Module = require('node:module')

const AUTHOR_CONFIG = 'crabpad.config.cjs'
const LEGACY_CONFIG = 'native.config.json'
const INVALID_ENTRY = 'Invalid author entry'
const MIN_WINDOW_DIM = 200
const MAX_WINDOW_DIM = 4096
const MAX_WINDOW_TITLE_LEN = 512

function validateWindowDimension(key, value) {
  if (value === undefined || value === null) return undefined
  if (!Number.isSafeInteger(value) || value < MIN_WINDOW_DIM || value > MAX_WINDOW_DIM) {
    throw new Error(`Invalid window.${key}: expected integer in ${MIN_WINDOW_DIM}..${MAX_WINDOW_DIM}`)
  }
  return value
}

function validateWindowBoolean(key, value) {
  if (value === undefined || value === null) return undefined
  if (typeof value !== 'boolean') {
    throw new Error(`Invalid window.${key}: expected boolean`)
  }
  return value
}

function validateWindowTitle(value) {
  if (value === undefined || value === null) return undefined
  if (typeof value !== 'string') {
    throw new Error('Invalid window.title: expected string')
  }
  if (value.length > MAX_WINDOW_TITLE_LEN) {
    throw new Error(`Invalid window.title: exceeds ${MAX_WINDOW_TITLE_LEN} characters`)
  }
  if (/[\x00-\x08\x0b-\x1f\x7f]/.test(value)) {
    throw new Error('Invalid window.title: control characters are not allowed')
  }
  return value
}

function validateWindowConfig(config) {
  if (config.window === undefined || config.window === null) return
  if (typeof config.window !== 'object' || Array.isArray(config.window)) {
    throw new Error('Invalid project config: window must be an object')
  }
  const win = config.window
  validateWindowTitle(win.title)
  validateWindowDimension('width', win.width)
  validateWindowDimension('height', win.height)
  const minWidth = validateWindowDimension('minWidth', win.minWidth)
  const minHeight = validateWindowDimension('minHeight', win.minHeight)
  const maxWidth = validateWindowDimension('maxWidth', win.maxWidth)
  const maxHeight = validateWindowDimension('maxHeight', win.maxHeight)
  if (minWidth !== undefined && maxWidth !== undefined && minWidth > maxWidth) {
    throw new Error(`Invalid window size constraints: minWidth (${minWidth}) > maxWidth (${maxWidth})`)
  }
  if (minHeight !== undefined && maxHeight !== undefined && minHeight > maxHeight) {
    throw new Error(`Invalid window size constraints: minHeight (${minHeight}) > maxHeight (${maxHeight})`)
  }
  for (const key of ['resizable', 'decorations', 'maximized', 'alwaysOnTop', 'visible', 'center']) {
    validateWindowBoolean(key, win[key])
  }
}

const BUILTIN_CAPABILITIES = new Set([
  'window',
  'windows',
  'clipboard',
  'store',
  'dialog',
  'shell',
  'app',
  'events',
])

function validateCapabilitiesConfig(config) {
  if (config.capabilities === undefined || config.capabilities === null) return
  if (!Array.isArray(config.capabilities)) {
    throw new Error('Invalid project config: capabilities must be an array of strings')
  }
  for (const item of config.capabilities) {
    if (typeof item !== 'string' || !item.trim() || item.length > 128) {
      throw new Error(`Invalid capability entry: ${JSON.stringify(item)}`)
    }
    const trimmed = item.trim()
    if (BUILTIN_CAPABILITIES.has(trimmed) || trimmed === 'invoke:*') continue
    if (trimmed.startsWith('invoke:')) {
      const target = trimmed.slice('invoke:'.length)
      if (target && !target.startsWith('.') && !target.endsWith('.') && !target.includes('..')
        && /^[A-Za-z0-9._-]+$/.test(target)) {
        continue
      }
    }
    throw new Error(`Invalid capability entry: ${trimmed}`)
  }
}

function validateBundleConfig(config) {
  if (config.bundle === undefined || config.bundle === null) return
  if (typeof config.bundle !== 'object' || Array.isArray(config.bundle)) {
    throw new Error('Invalid project config: bundle must be an object')
  }
  const { binaryName, publisher, targets, copyright } = config.bundle
  if (binaryName !== undefined && binaryName !== null) {
    if (typeof binaryName !== 'string' || !/^[A-Za-z0-9][A-Za-z0-9_-]{0,63}$/.test(binaryName)) {
      throw new Error('Invalid bundle.binaryName: expected ASCII slug (1..64)')
    }
  }
  if (publisher !== undefined && publisher !== null && typeof publisher !== 'string') {
    throw new Error('Invalid bundle.publisher: expected string')
  }
  if (copyright !== undefined && copyright !== null && typeof copyright !== 'string') {
    throw new Error('Invalid bundle.copyright: expected string')
  }
  if (targets !== undefined && targets !== null) {
    const allowed = new Set(['windows-inno', 'macos-app', 'linux-appimage'])
    if (!Array.isArray(targets) || !targets.length || targets.some(t => !allowed.has(t))) {
      throw new Error('Invalid bundle.targets: expected non-empty subset of windows-inno, macos-app, linux-appimage')
    }
  }
}

function validateAppConfig(config) {
  if (config.app === undefined || config.app === null) return
  if (typeof config.app !== 'object' || Array.isArray(config.app)) {
    throw new Error('Invalid project config: app must be an object')
  }
  const { identifier, name, version } = config.app
  if (identifier !== undefined && identifier !== null) {
    if (typeof identifier !== 'string' || !identifier.length || identifier.length > 128
      || identifier.startsWith('.') || identifier.endsWith('.') || identifier.includes('..')
      || !/^[A-Za-z0-9._-]+$/.test(identifier)) {
      throw new Error('Invalid app.identifier: expected ASCII identifier using letters, digits, ., -, _')
    }
  }
  if (name !== undefined && name !== null && typeof name !== 'string') {
    throw new Error('Invalid app.name: expected string')
  }
  if (version !== undefined && version !== null && typeof version !== 'string') {
    throw new Error('Invalid app.version: expected string')
  }
}

function loadConfig(configFile, read) {
  const source = String(read(configFile))
  if (path.extname(configFile).toLowerCase() === '.json') return JSON.parse(source)

  const loaded = new Module(configFile, module)
  loaded.filename = configFile
  loaded.paths = Module._nodeModulePaths(path.dirname(configFile))
  loaded._compile(source, configFile)
  return loaded.exports
}

function resolveProjectAsset(root, assetPath, allowedExtensions, errorLabel) {
  if (typeof assetPath !== 'string' || !assetPath.trim() || assetPath !== assetPath.trim()
    || assetPath.includes('\0') || path.isAbsolute(assetPath) || path.win32.isAbsolute(assetPath)
    || /^[a-z]:/i.test(assetPath)
    || assetPath.split(/[\\/]/).includes('..')) throw new Error(errorLabel)

  const extension = path.extname(assetPath).toLowerCase()
  if (!allowedExtensions.includes(extension)) throw new Error(errorLabel)

  const resolvedFile = path.resolve(root, assetPath)
  const relative = path.relative(root, resolvedFile)
  if (!relative || relative === '..' || relative.startsWith(`..${path.sep}`) || path.isAbsolute(relative)) {
    throw new Error(errorLabel)
  }

  let stat
  try { stat = fs.lstatSync(resolvedFile) }
  catch { throw new Error(`${errorLabel}: file not found: ${assetPath}`) }
  if (!stat.isFile() || stat.isSymbolicLink()) {
    throw new Error(`${errorLabel}: expected a regular ${allowedExtensions.join(' or ')} file: ${assetPath}`)
  }

  const realRoot = fs.realpathSync(root)
  const realFile = fs.realpathSync(resolvedFile)
  const realRelative = path.relative(realRoot, realFile)
  if (!realRelative || realRelative === '..' || realRelative.startsWith(`..${path.sep}`) || path.isAbsolute(realRelative)) {
    throw new Error(errorLabel)
  }
  return resolvedFile
}

function resolveEntry(root, entry) {
  return resolveProjectAsset(root, entry, ['.vue', '.js'], INVALID_ENTRY)
}

function resolveWindowIcon(root, config) {
  const icon = config.window?.icon
  if (icon === undefined || icon === null) return null
  return resolveProjectAsset(root, icon, ['.png'], 'Invalid window.icon')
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
  validateWindowConfig(config)
  validateAppConfig(config)
  validateCapabilitiesConfig(config)
  validateBundleConfig(config)

  return { config, configFile, entryFile: resolveEntry(root, config.entry), iconFile: resolveWindowIcon(root, config) }
}

module.exports = { loadProjectConfig }
