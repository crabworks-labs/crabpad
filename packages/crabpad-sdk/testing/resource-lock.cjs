'use strict'
const fs = require('node:fs')
const path = require('node:path')
const crypto = require('node:crypto')

const WAIT_MS = 100
const STALE_PARTIAL_MS = 30_000
const DEFAULT_TIMEOUT_MS = 39 * 60 * 1000

function isAlive(pid) {
  try {
    process.kill(pid, 0)
    return true
  } catch (error) {
    return error.code !== 'ESRCH'
  }
}

function releaseFile(file, token) {
  try {
    const record = JSON.parse(fs.readFileSync(file, 'utf8'))
    if (record.token === token) fs.unlinkSync(file)
  } catch (error) {
    if (error.code !== 'ENOENT') throw error
  }
}

function reclaimStaleFile(file) {
  let stat
  try { stat = fs.lstatSync(file) } catch (error) {
    if (error.code === 'ENOENT') return true
    throw error
  }
  if (stat.isSymbolicLink() || !stat.isFile()) throw new Error(`Resource lock is not an ordinary file: ${file}`)

  let record
  try { record = JSON.parse(fs.readFileSync(file, 'utf8')) } catch (error) {
    if (error.code !== undefined && error.code !== 'ENOENT') throw error
  }
  const stale = Number.isSafeInteger(record?.pid) && record.pid > 0
    ? !isAlive(record.pid)
    : Date.now() - stat.mtimeMs > STALE_PARTIAL_MS
  if (!stale) return false

  const token = crypto.randomBytes(16).toString('hex')
  const current = `${file}.stale-${process.pid}-${token}`
  try { fs.renameSync(file, current) } catch (error) {
    if (error.code === 'ENOENT') return true
    throw error
  }

  let moved
  try { moved = JSON.parse(fs.readFileSync(current, 'utf8')) } catch (error) {
    if (error.code !== undefined && error.code !== 'ENOENT') throw error
  }
  if (record === undefined && moved === undefined || record?.token === moved?.token) {
    fs.unlinkSync(current)
    return true
  }
  try { fs.renameSync(current, file) } catch (error) {
    throw new AggregateError([error], `Resource lock changed during stale recovery: ${file}`)
  }
  return false
}

function reclaimStaleLock(file) {
  const reclaim = `${file}.reclaim`
  const token = crypto.randomBytes(16).toString('hex')
  let descriptor
  try {
    descriptor = fs.openSync(reclaim, 'wx', 0o600)
    fs.writeFileSync(descriptor, JSON.stringify({ pid: process.pid, token }))
    fs.closeSync(descriptor)
    descriptor = undefined
  } catch (error) {
    if (descriptor !== undefined) fs.closeSync(descriptor)
    // A recovery marker is never reclaimed by a competing waiter. An interrupted
    // recovery requires a fresh test run, so it cannot displace a new owner. Windows reports a
    // marker that another waiter still holds open as EPERM/EACCES/EBUSY rather than EEXIST; with
    // several test workers racing for one resource all of them mean "another waiter is recovering".
    if (error.code === 'EEXIST' || error.code === 'EPERM' || error.code === 'EACCES' || error.code === 'EBUSY') return false
    throw error
  }

  try {
    return reclaimStaleFile(file)
  } finally {
    releaseFile(reclaim, token)
  }
}

function lockDirectory() {
  const temp = process.env.CRABPAD_TEST_TMP
  if (!temp || !path.isAbsolute(temp)) throw new Error('CRABPAD_TEST_TMP must be an absolute path before acquiring a test resource lock')
  const tempRoot = path.resolve(temp)
  const rootInfo = fs.lstatSync(tempRoot)
  if (rootInfo.isSymbolicLink() || !rootInfo.isDirectory()) throw new Error(`Test resource temp root is not an ordinary directory: ${tempRoot}`)
  for (let current = tempRoot; ; current = path.dirname(current)) {
    const info = fs.lstatSync(current)
    if (info.isSymbolicLink() || !info.isDirectory()) throw new Error(`Test resource path contains a link or non-directory: ${current}`)
    if (path.dirname(current) === current) break
  }
  const directory = path.join(tempRoot, 'resource-locks')
  fs.mkdirSync(directory, { recursive: true })
  const info = fs.lstatSync(directory)
  if (info.isSymbolicLink() || !info.isDirectory()) throw new Error(`Test resource lock directory is not ordinary: ${directory}`)
  return directory
}

function acquire(name, timeoutMs, directory) {
  if (typeof name !== 'string' || !/^[A-Za-z0-9][A-Za-z0-9_-]{0,63}$/.test(name)) throw new Error(`Invalid test resource name: ${name}`)
  if (!Number.isSafeInteger(timeoutMs) || timeoutMs < 1) throw new Error('Resource lock timeout must be a positive integer')
  const file = path.join(directory ?? lockDirectory(), `${name}.lock`)
  const token = crypto.randomBytes(16).toString('hex')
  const deadline = Date.now() + timeoutMs
  const candidate = `${file}.${process.pid}-${token}`
  // Publish a complete record so stale-partial recovery cannot remove a live owner.
  fs.writeFileSync(candidate, JSON.stringify({ pid: process.pid, token }), { flag: 'wx', mode: 0o600 })
  try {
    while (true) {
      try {
        fs.linkSync(candidate, file)
        return () => releaseFile(file, token)
      } catch (error) {
        if (error.code !== 'EEXIST') throw error
      }
      if (reclaimStaleLock(file)) continue
      if (Date.now() >= deadline) throw new Error(`Timed out waiting for test resource lock: ${name}`)
      Atomics.wait(new Int32Array(new SharedArrayBuffer(4)), 0, 0, WAIT_MS)
    }
  } finally {
    fs.unlinkSync(candidate)
  }
}

function withResourceLockSync(name, operation, { timeoutMs = DEFAULT_TIMEOUT_MS } = {}) {
  if (typeof operation !== 'function') throw new Error('Resource lock operation must be a function')
  const release = acquire(name, timeoutMs)
  try { return operation() } finally { release() }
}

async function withResourceLock(name, operation, { directory, timeoutMs = DEFAULT_TIMEOUT_MS } = {}) {
  const release = acquire(name, timeoutMs, directory)
  try { return await operation() } finally { release() }
}

module.exports = { withResourceLockSync, withResourceLock, DEFAULT_TIMEOUT_MS }
