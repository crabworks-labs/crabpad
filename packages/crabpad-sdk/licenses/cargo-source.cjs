'use strict'
const fs = require('node:fs')
const path = require('node:path')
const { createHash } = require('node:crypto')
const { spawnSync } = require('node:child_process')
const sha256 = value => createHash('sha256').update(value).digest('hex')
const hex = /^[a-f0-9]{64}$/
const key = ({ name, version, source }) => JSON.stringify([name, version, source ?? null])

// This selects identity from Cargo's generated v3/v4 format, not arbitrary TOML.
// A syntax change must fail visibly rather than silently trusting partial rows.
function lockPackages(bytes) {
  const packages = new Map()
  const blocks = bytes.toString('utf8').split(/^\[\[(package|patch\.unused)\]\][ \t]*\r?$/m)
  if (blocks.length === 1 || !/^(?:[ \t]*(?:#.*)?\r?\n)*version = [34][ \t]*(?:\r?\n[ \t]*)*$/.test(blocks[0])) {
    throw new Error('Invalid Cargo.lock header or empty package table')
  }
  const fail = field => { throw new Error(`Invalid or duplicate Cargo.lock package ${field}`) }
  const literal = '"(?:[^"\\\\\\x00-\\x1f]|\\\\.)*"'
  const field = new RegExp(`^(name|version|source|checksum)\\s*=\\s*(${literal})$`)
  const dep = new RegExp(`^${literal},?$`)
  for (let i = 1; i < blocks.length; i += 2) {
    const row = {}
    let inDeps = false, hasDeps = false
    for (const raw of blocks[i + 1].split(/\r?\n/)) {
      const line = raw.trim()
      if (!line || line.startsWith('#')) continue
      if (inDeps) {
        if (line === ']') inDeps = false
        else if (!dep.test(line)) fail('dependencies')
      } else if (line === 'dependencies = [' && !hasDeps) {
        inDeps = hasDeps = true
      } else {
        const match = field.exec(line)
        if (!match || Object.hasOwn(row, match[1])) fail(`field: ${line.slice(0, 24)}`)
        try { row[match[1]] = JSON.parse(match[2]) } catch { fail(match[1]) }
      }
    }
    if (inDeps || !row.name || !row.version || row.source?.startsWith('registry+') && !hex.test(row.checksum ?? '')
        || row.checksum !== undefined && !hex.test(row.checksum) || packages.has(key(row))) fail('identity')
    if (blocks[i] === 'package') packages.set(key(row), row)
  }
  if (!packages.size) throw new Error('Invalid Cargo.lock: no selected package rows')
  return packages
}
function lockedChecksum(packages, pkg) {
  const checksum = packages.get(key(pkg))?.checksum
  if (!hex.test(checksum || '')) throw new Error(`Exact Cargo.lock registry checksum missing: ${pkg.name}@${pkg.version}`)
  return checksum
}
function crateArchive(manifest, pkg) {
  const sourceRoot = path.dirname(path.dirname(manifest))
  const src = path.dirname(sourceRoot)
  if (path.basename(src) !== 'src' || path.basename(path.dirname(src)) !== 'registry') return null
  return path.join(path.dirname(src), 'cache', path.basename(sourceRoot), `${pkg.name}-${pkg.version}.crate`)
}
function verifiedArchive(archive, pkg, expected) {
  if (!archive) return null
  let stat
  try { stat = fs.lstatSync(archive) } catch (error) {
    if (error.code === 'ENOENT') return null
    throw error
  }
  if (!stat.isFile() || !stat.size || stat.size > 128 * 1024 * 1024) throw new Error(`Invalid Cargo registry archive: ${pkg.name}@${pkg.version}`)
  const packed = fs.readFileSync(archive)
  const actual = sha256(packed)
  if (actual !== expected) throw new Error(`Cargo registry archive checksum mismatch: ${pkg.name}@${pkg.version}; expected=${expected}; actual=${actual}`)
  return packed
}
function archiveChecksum(archive, pkg, expected) {
  return verifiedArchive(archive, pkg, expected) === null ? null : expected
}
function verifyArchiveMembers(archive, pkg, expected, members) {
  const packed = verifiedArchive(archive, pkg, expected)
  if (packed === null) return null
  for (const { member, value } of members) {
    if (!member || path.isAbsolute(member) || member.split('/').some(part => !part || part === '.' || part === '..')) {
      throw new Error(`Invalid Cargo archive member: ${pkg.name}@${pkg.version}/${member}`)
    }
    // Read only the requested member from the same verified archive bytes. Nothing is extracted to disk.
    const read = spawnSync(process.platform === 'win32' ? 'tar.exe' : 'tar',
      ['-xzOf', '-', `${pkg.name}-${pkg.version}/${member}`],
      { input: packed, timeout: 30000, maxBuffer: 1024 * 1024 + 1, windowsHide: true })
    if (read.error || read.status !== 0 || !read.stdout.equals(value)) {
      throw new Error(`Cargo archive member mismatch: ${pkg.name}@${pkg.version}/${member}; ${read.error?.message || read.stderr?.toString('utf8').trim() || 'unpacked bytes differ'}`)
    }
  }
  return expected
}
module.exports = { sha256, lockedChecksum, lockPackages, crateArchive, archiveChecksum, verifyArchiveMembers }
