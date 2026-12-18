'use strict'
const fs = require('node:fs')
const path = require('node:path')
const { createHash } = require('node:crypto')

function inventoryStarter(directory, prefix = '') {
  const full = path.join(directory, prefix)
  if (!fs.lstatSync(full).isDirectory()) throw new Error(`SDK starter directory required: ${full}`)
  return fs.readdirSync(full).sort().flatMap(name => {
    const relative = prefix ? `${prefix}/${name}` : name
    const file = path.join(directory, relative)
    const stat = fs.lstatSync(file)
    if (stat.isDirectory()) return inventoryStarter(directory, relative)
    if (!stat.isFile()) throw new Error(`SDK starter contains a linked or unsupported file: ${relative}`)
    return [{ path: relative, sha256: digest(file) }]
  })
}

function digest(file) {
  return createHash('sha256').update(fs.readFileSync(file)).digest('hex')
}

function initProject(sdk, output, { template = 'blank' } = {}) {
  const normalized = template === 'vue' ? 'blank' : String(template || 'blank').trim()
  if (normalized !== 'blank' && normalized !== 'desktop-shell') {
    throw new Error(`Unsupported starter template: ${template}; expected blank or desktop-shell`)
  }
  const destination = path.resolve(output)
  if (fs.existsSync(destination)) throw new Error(`Output already exists; refusing overwrite: ${destination}`)
  const seed = path.join(sdk, 'starter')
  const manifest = JSON.parse(fs.readFileSync(path.join(sdk, 'starter.manifest.json'), 'utf8'))
  const files = inventoryStarter(seed)
  if (manifest.version !== 1 || JSON.stringify(manifest.files) !== JSON.stringify(files)) {
    throw new Error('SDK starter changed: the file list or SHA-256 hashes do not match')
  }
  let overlayDir = null
  let overlayFiles = []
  if (normalized !== 'blank') {
    overlayDir = path.join(sdk, 'templates', normalized)
    const expectedOverlay = manifest.templates?.[normalized]
    if (!expectedOverlay || !fs.existsSync(overlayDir)) {
      throw new Error(`SDK starter template missing: ${normalized}`)
    }
    overlayFiles = inventoryStarter(overlayDir)
    if (JSON.stringify(expectedOverlay) !== JSON.stringify(overlayFiles)) {
      throw new Error(`SDK starter template changed: ${normalized}`)
    }
  }
  fs.mkdirSync(path.dirname(destination), { recursive: true })
  fs.mkdirSync(destination)
  const marker = path.join(destination, 'INCOMPLETE.txt')
  fs.writeFileSync(marker, 'SDK init incomplete\n', { flag: 'wx' })
  for (const { path: name, sha256 } of files) {
    const to = path.join(destination, name)
    const from = path.join(seed, name)
    if (!fs.lstatSync(from).isFile()) throw new Error(`SDK starter changed during copy: ${name}`)
    fs.mkdirSync(path.dirname(to), { recursive: true })
    fs.copyFileSync(from, to, fs.constants.COPYFILE_EXCL)
    if (digest(to) !== sha256) throw new Error(`SDK starter changed during copy: ${name}`)
  }
  for (const { path: name, sha256 } of overlayFiles) {
    const to = path.join(destination, name)
    const from = path.join(overlayDir, name)
    if (!fs.lstatSync(from).isFile()) throw new Error(`SDK starter template changed during copy: ${name}`)
    fs.mkdirSync(path.dirname(to), { recursive: true })
    fs.copyFileSync(from, to)
    if (digest(to) !== sha256) throw new Error(`SDK starter template changed during copy: ${name}`)
  }
  fs.unlinkSync(marker)
  return destination
}

module.exports = { initProject, inventoryStarter }
