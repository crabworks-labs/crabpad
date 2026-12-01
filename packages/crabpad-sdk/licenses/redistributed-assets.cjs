'use strict'
const fs = require('node:fs')
const path = require('node:path')
const { createHash } = require('node:crypto')

const indexName = 'asset-license-sources.json'
const hex = /^[a-f0-9]{64}$/
const safe = name => typeof name === 'string' && /^[A-Za-z0-9._/-]{1,240}$/.test(name)
  && name.split('/').every(part => part && part !== '.' && part !== '..')
const assertPath = name => {
  if (!safe(name)) throw new Error(`Invalid redistribution asset path: ${name}`)
  return name
}
const digest = value => createHash('sha256').update(value).digest('hex')
function observed(directory, row, material = false) {
  const name = assertPath(row.path)
  if (!hex.test(row.sha256) || !Number.isSafeInteger(row.size) || row.size < 1) throw new Error(`Invalid redistribution asset identity: ${name}`)
  const file = path.join(directory, name)
  try {
    const stat = fs.lstatSync(file)
    if (!stat.isFile() || stat.nlink !== 1 || stat.size !== row.size || material && stat.size > 1024 * 1024) {
      throw new Error(`expected a plain ${row.size}-byte file; found ${stat.size} bytes`)
    }
    const fd = fs.openSync(file, 'r')
    try {
      const hash = createHash('sha256')
      const data = Buffer.allocUnsafe(material ? stat.size : Math.min(stat.size, 1024 * 1024))
      let total = 0, n
      while (total < stat.size && (n = fs.readSync(fd, data, material ? total : 0,
        Math.min(stat.size - total, material ? stat.size - total : data.length), null))) {
        hash.update(material ? data.subarray(total, total + n) : data.subarray(0, n))
        total += n
      }
      if (total !== stat.size || fs.fstatSync(fd).size !== stat.size || hash.digest('hex') !== row.sha256) throw new Error('size/SHA-256 mismatch')
      return material ? data : undefined
    } finally { fs.closeSync(fd) }
  } catch (error) { throw new Error(`Redistribution asset ${name}: ${error.message}`) }
}
function parse(bytes) {
  const index = JSON.parse(bytes.toString('utf8'))
  if (index?.schemaVersion !== 1 || !Array.isArray(index.groups) || !index.groups.length || index.groups.length > 32) {
    throw new Error('Invalid redistribution asset license index')
  }
  const seen = new Set(), inputs = new Set()
  for (const group of index.groups) {
    if (!/^[a-z0-9-]+$/.test(group.id) || seen.has(group.id) || !group.license || !group.evidence
        || !Array.isArray(group.files) || !group.files.length || !Array.isArray(group.materials) || !group.materials.length) {
      throw new Error('Invalid redistribution asset license group')
    }
    seen.add(group.id)
    for (const row of group.files) {
      if (!/^(fonts|asr|plugins)\//.test(assertPath(row.path)) || inputs.has(row.path)) throw new Error(`Invalid or duplicate redistribution asset: ${row.path}`)
      inputs.add(row.path)
    }
    for (const row of group.materials) {
      assertPath(row.path)
      if (!['shipped', 'original'].includes(row.origin) || !/^https:\/\//.test(row.source) || !hex.test(row.sha256)) {
        throw new Error(`Invalid redistribution license material: ${row.path}`)
      }
    }
  }
  return index.groups
}
const materialName = row => `asset-texts/${row.sha256}.txt`
const licenseScope = {
  fonts: name => /\.(?:ttf|otf|ttc|woff2?)$/i.test(name),
  asr: name => /\.(?:dll|onnx|ort)$/i.test(name),
  plugins: name => /(?:\/vendor\/|\.monarch\.json$)/i.test(name),
}
function checkCoverage(source, groups) {
  const covered = new Set(groups.flatMap(group => [...group.files, ...group.materials.filter(row => row.origin === 'shipped')]).map(row => row.path))
  for (const [scope, matches] of Object.entries(licenseScope)) {
    if (!fs.existsSync(path.join(source, scope))) continue
    const pending = [scope]
    while (pending.length) {
      const relative = pending.pop()
      for (const entry of fs.readdirSync(path.join(source, relative), { withFileTypes: true })) {
        const name = `${relative}/${entry.name}`
        if (entry.isDirectory()) pending.push(name)
        else if (matches(name) && (!entry.isFile() || !covered.has(name))) throw new Error(`Unregistered redistribution asset: ${name}`)
      }
    }
  }
}
function captureAssets(source, indexFile, contents) {
  const stat = fs.lstatSync(indexFile)
  if (!stat.isFile() || !stat.size || stat.size > 1024 * 1024) throw new Error('Required bounded redistribution asset license index')
  const bytes = fs.readFileSync(indexFile)
  const groups = parse(bytes)
  checkCoverage(source, groups)
  contents.set(indexName, bytes)
  for (const group of groups) {
    for (const row of group.files) observed(source, row)
    for (const row of group.materials) {
      const value = observed(row.origin === 'shipped' ? source : path.dirname(indexFile), row, true)
      contents.set(materialName(row), value)
    }
  }
  return { path: indexName, sha256: digest(bytes), groups: groups.map(group => group.id) }
}
function verifyAssets(reference, contents, source) {
  const bytes = contents.get(indexName)
  if (!bytes || reference?.path !== indexName || digest(bytes) !== reference.sha256) throw new Error('Redistribution asset license index mismatch')
  const groups = parse(bytes)
  if (JSON.stringify(groups.map(group => group.id)) !== JSON.stringify(reference.groups)) throw new Error('Redistribution asset license group set mismatch')
  if (source) checkCoverage(source, groups)
  for (const group of groups) {
    if (source) for (const row of group.files) observed(source, row)
    for (const row of group.materials) {
      const value = contents.get(materialName(row))
      if (!value || value.length !== row.size || digest(value) !== row.sha256) throw new Error(`Redistribution license text mismatch: ${row.path}`)
      if (source && row.origin === 'shipped') observed(source, row)
    }
  }
  return groups
}
module.exports = { captureAssets, verifyAssets }
