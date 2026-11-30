'use strict'
const assert = require('node:assert/strict')
const fs = require('node:fs')
const path = require('node:path')
const test = require('node:test')
const { ownedScratch } = require('../helpers/cargo-target.cjs')

function assets(t) {
  const root = ownedScratch(t, 'asset-tree-')
  const source = path.join(root, 'source')
  const output = path.join(root, 'output')
  fs.mkdirSync(path.join(source, 'models', '.cache'), { recursive: true })
  fs.writeFileSync(path.join(source, 'models', 'model.bin'), Buffer.from([0, 1, 255]))
  fs.writeFileSync(path.join(source, 'models', '.cache', 'intermediate.txt'), 'skip this')
  return { root, source, output }
}

test('product asset copy applies its filter and preserves the bytes of included files', t => {
  const { copyAssetTree } = require('../../build/copy-assets.cjs')
  const { copyTree } = require('../../../../packages/crabpad-sdk/crabpad/package/package-app.cjs')
  assert.equal(typeof copyAssetTree, 'function')
  const { source, output } = assets(t)
  copyTree(source, output, (_absolute, name, entry) => entry.isDirectory() && name === '.cache')
  assert.deepEqual(fs.readdirSync(path.join(output, 'models')), ['model.bin'])
  assert.deepEqual(fs.readFileSync(path.join(output, 'models', 'model.bin')), Buffer.from([0, 1, 255]))
})

test('asset tree refuses links before a skip rule and verified copies refuse existing files', t => {
  const { copyAssetTree } = require('../../build/copy-assets.cjs')
  const { root, source, output } = assets(t)
  copyAssetTree(source, output, { verified: true })
  assert.throws(() => copyAssetTree(source, output, { verified: true }), { code: 'EEXIST' })
  const outside = path.join(root, 'outside')
  fs.mkdirSync(outside)
  const link = path.join(source, 'link')
  fs.symlinkSync(outside, link, process.platform === 'win32' ? 'junction' : 'dir')
  assert.throws(() => copyAssetTree(source, path.join(root, 'other'), { shouldSkip: (_, name) => name === 'link' }), /linked asset/i)
})
