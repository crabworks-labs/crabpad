'use strict'
const test = require('node:test')
const assert = require('node:assert/strict')
const fs = require('node:fs')
const path = require('node:path')
const { spawn, spawnSync } = require('node:child_process')
const { testTempRoot } = require('../helpers/project-temp.cjs')

const ROOT = path.resolve(__dirname, '../../../..')
const LOCK = path.join(ROOT, 'packages/crabpad-sdk/testing/resource-lock.cjs')

test('GPU resource lock serializes independent test worker processes', async t => {
  const directory = fs.mkdtempSync(path.join(testTempRoot(ROOT), 'resource-lock-'))
  t.after(() => fs.rmSync(directory, { recursive: true, force: true }))
  const log = path.join(directory, 'order.log')
  const script = [
    "const fs = require('node:fs')",
    "const { withResourceLockSync } = require(process.argv[1])",
    "withResourceLockSync('gpu', () => {",
    "  fs.appendFileSync(process.argv[2], process.argv[3] + ':begin\\n')",
    "  Atomics.wait(new Int32Array(new SharedArrayBuffer(4)), 0, 0, 150)",
    "  fs.appendFileSync(process.argv[2], process.argv[3] + ':end\\n')",
    '})',
  ].join('\n')
  const run = label => new Promise((resolve, reject) => {
    const child = spawn(process.execPath, ['-e', script, LOCK, log, label], {
      env: { ...process.env, CRABPAD_TEST_TMP: directory }, windowsHide: true,
      stdio: ['ignore', 'pipe', 'pipe'],
    })
    let output = ''
    child.stdout.setEncoding('utf8').on('data', chunk => { output += chunk })
    child.stderr.setEncoding('utf8').on('data', chunk => { output += chunk })
    child.once('error', reject)
    child.once('close', code => code === 0 ? resolve(output) : reject(new Error(`worker ${label} exit=${code}: ${output}`)))
  })

  await Promise.all([run('a'), run('b')])
  const rows = fs.readFileSync(log, 'utf8').trim().split(/\r?\n/)
  assert.equal(rows.length, 4)
  assert.equal(rows[0].split(':')[0], rows[1].split(':')[0], rows.join(', '))
  assert.equal(rows[0].split(':')[1], 'begin')
  assert.equal(rows[1].split(':')[1], 'end')
  assert.equal(rows[2].split(':')[0], rows[3].split(':')[0], rows.join(', '))
  assert.equal(rows[2].split(':')[1], 'begin')
  assert.equal(rows[3].split(':')[1], 'end')
  assert.notEqual(rows[0].split(':')[0], rows[2].split(':')[0])
})

test('GPU resource lock removes a stale partial lock left by a terminated worker', async t => {
  const directory = fs.mkdtempSync(path.join(testTempRoot(ROOT), 'resource-lock-stale-'))
  t.after(() => fs.rmSync(directory, { recursive: true, force: true }))
  const lockDirectory = path.join(directory, 'resource-locks')
  fs.mkdirSync(lockDirectory)
  const lockFile = path.join(lockDirectory, 'gpu.lock')
  fs.writeFileSync(lockFile, '{"pid":', { flag: 'wx' })
  const stale = new Date(Date.now() - 60_000)
  fs.utimesSync(lockFile, stale, stale)
  const script = [
    "const { withResourceLockSync } = require(process.argv[1])",
    "withResourceLockSync('gpu', () => process.stdout.write('acquired\\n'))",
  ].join('\n')
  const child = spawnSync(process.execPath, ['-e', script, LOCK], {
    env: { ...process.env, CRABPAD_TEST_TMP: directory }, encoding: 'utf8', windowsHide: true,
  })
  assert.ifError(child.error)
  assert.equal(child.status, 0, child.stderr)
  assert.equal(child.stdout, 'acquired\n')
  assert.deepEqual(fs.readdirSync(lockDirectory), [])
})

test('GPU resource lock fails closed when interrupted recovery left a marker', async t => {
  const directory = fs.mkdtempSync(path.join(testTempRoot(ROOT), 'resource-lock-reclaim-'))
  t.after(() => fs.rmSync(directory, { recursive: true, force: true }))
  const lockDirectory = path.join(directory, 'resource-locks')
  fs.mkdirSync(lockDirectory)
  const lockFile = path.join(lockDirectory, 'gpu.lock')
  const deadPid = Number(spawnSync(process.execPath, ['-e', 'process.stdout.write(String(process.pid))'], { encoding: 'utf8' }).stdout)
  fs.writeFileSync(lockFile, JSON.stringify({ pid: deadPid, token: 'stale-lock' }), { flag: 'wx' })
  fs.writeFileSync(`${lockFile}.reclaim`, JSON.stringify({ pid: deadPid, token: 'stale-reclaim' }), { flag: 'wx' })
  const script = [
    "const { withResourceLockSync } = require(process.argv[1])",
    "withResourceLockSync('gpu', () => process.stdout.write('acquired\\n'), { timeoutMs: 350 })",
  ].join('\n')
  const child = spawnSync(process.execPath, ['-e', script, LOCK], {
    env: { ...process.env, CRABPAD_TEST_TMP: directory }, encoding: 'utf8', windowsHide: true,
  })
  assert.ifError(child.error)
  assert.notEqual(child.status, 0, 'a second recovery must not enter while the guard exists')
  assert.equal(child.stdout, '')
  assert.match(child.stderr, /Timed out waiting for test resource lock: gpu/)
  assert.deepEqual(fs.readdirSync(lockDirectory).sort(), ['gpu.lock', 'gpu.lock.reclaim'])
})
