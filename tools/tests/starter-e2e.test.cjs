const { testTempRoot } = require('./helpers/project-temp.cjs')
const test = require('node:test')
const assert = require('node:assert/strict')
const fs = require('node:fs')
const path = require('node:path')
const { spawnSync } = require('node:child_process')
const { createScaffold } = require('../create-scaffold.cjs')
const root = path.resolve(__dirname, '../..')

function run(project, mode) {
  const result = spawnSync(process.execPath, [path.join(project, 'native/cli.cjs'), mode], {
    cwd: path.dirname(root), encoding: 'utf8', timeout: 180000,
    env: { ...process.env, CRABPAD_NODE_MODULES: path.join(root, 'ui/node_modules') },
  })
  return result
}

test('starter E2E: independent project builds, renders scoped components, rejects bad edits and packages', t => {
  const parent = fs.mkdtempSync(path.join(testTempRoot(root), 'starter-e2e-'))
  const project = path.join(parent, '独立 作者页')
  createScaffold(project)
  const author = path.join(project, 'src/App.vue')
  fs.writeFileSync(author, `<script setup>import Child from './Child.vue'; import { ref } from 'vue'; const count=ref(0)</script>
<template><main class="page"><h1>Independent source</h1><button @click="count++">Count: {{count}}</button><Child/></main></template>
<style scoped>.page { padding: 24px; gap: 12px; display: flex; flex-direction: column; align-items: flex-start; } h1 { color:#f02040; font-size:24px; }</style>`)
  fs.writeFileSync(path.join(project, 'src/Child.vue'), '<template><h1 class="child">Pure template child</h1></template><style scoped>.child { color:#164fed; font-size:20px; }</style>')
  const first = run(project, 'build')
  fs.writeFileSync(path.join(parent, 'build.log'), `${first.stdout || ''}${first.stderr || ''}`)
  assert.ifError(first.error)
  assert.equal(first.status, 0, first.stderr || first.stdout)
  const pointer = path.join(project, 'target/current.txt')
  const generation = fs.readFileSync(pointer, 'utf8').trim()
  const directory = path.join(project, 'target/build', generation)
  const table = fs.readFileSync(path.join(directory, 'author.tbl'), 'utf8')
  assert.ok(new Set([...table.matchAll(/data-v-[a-z0-9]+/g)].map(match => match[0])).size >= 2, 'parent and child scopes must be distinct')
  const png = path.join(parent, 'author.png')
  const image = spawnSync(path.join(project, 'native/crabpad-native.exe'), ['--root', directory, '--shot', png], { cwd: parent, encoding: 'utf8', timeout: 120000 })
  assert.ifError(image.error)
  assert.equal(image.status, 0, image.stderr || image.stdout)
  const decoded = require('../check-webref.cjs').decodePng(png)
  const pixels = decoded.px
  let red = 0, blue = 0
  for (let i = 0; i < pixels.length; i += decoded.ch) {
    if (pixels[i] > 170 && pixels[i + 1] < 90 && pixels[i + 2] < 130) red++
    if (pixels[i + 2] > 160 && pixels[i] < 70 && pixels[i + 1] < 130) blue++
  }
  assert.ok(red > 20 && blue > 20, `scope colors must both reach GPU: red=${red} blue=${blue}`)
  const before = fs.readFileSync(author, 'utf8')
  fs.writeFileSync(author, '<script setup>const = broken;</script>')
  const bad = run(project, 'build')
  fs.writeFileSync(path.join(parent, 'bad-build.log'), `${bad.stdout || ''}${bad.stderr || ''}`)
  assert.notEqual(bad.status, 0)
  assert.equal(fs.readFileSync(pointer, 'utf8').trim(), generation, 'failed build cannot claim a new successful generation')
  fs.writeFileSync(author, before)
  const packaged = run(project, 'package')
  fs.writeFileSync(path.join(parent, 'package.log'), `${packaged.stdout || ''}${packaged.stderr || ''}`)
  assert.equal(packaged.status, 0, packaged.stderr || packaged.stdout)
  assert.match(packaged.stdout, /CANDIDATE_ONLY/)
  t.diagnostic(`Author E2E evidence=${parent}; shared installed JS dependencies, not offline distribution certification`)
})
