const { testTempRoot } = require('../helpers/project-temp.cjs')
const test = require('node:test')
const assert = require('node:assert/strict')
const fs = require('node:fs')
const path = require('node:path')
const compiler = require('../../../../ui/node_modules/@vue/compiler-sfc')
const { transformSync } = require('../../../../ui/node_modules/esbuild')
const { devIdentity } = require('../../project/scaffold-dev.cjs')
const { hash } = require('../helpers/native-ui-compiler.cjs')
const root = path.resolve(__dirname, '../../../..')

function identity(source, name = 'Page.vue') {
  const directory = fs.mkdtempSync(path.join(testTempRoot(root), 'dev-identity-'))
  const file = path.join(directory, name)
  fs.writeFileSync(file, source)
  return { directory, file, read: () => devIdentity([file], directory, compiler, hash, undefined, transformSync) }
}

for (const text of ['Please import data', 'Please export results']) {
  test(`dev identity accepts literal template text: ${text}`, () => {
    const page = identity(`<template><p>${text}</p></template>`)
    const result = page.read()
    assert.equal(result.patches.length, 1)
    assert.ok(result.patches[0].code.includes(text))
    assert.doesNotThrow(() => new Function(`${result.patches[0].code}\nreturn render`))
  })
}

test('dev script identity includes template-dependent TypeScript setup exports', () => {
  const script = '<script setup lang="ts">import { a, b } from "./values"; console.log(b)</script>'
  const page = identity(`${script}<template><p>{{ a }}</p></template>`)
  const original = page.read()
  fs.writeFileSync(page.file, `${script}<template><p>{{ b }}</p></template>`)
  const changed = page.read()
  assert.notEqual(changed.scriptHash, original.scriptHash, 'template-dependent setup return changed: runtime must remount')
})

test('ordinary template and style changes retain the compiled setup identity', () => {
  const script = '<script setup>import { ref } from "vue"; const count = ref(0)</script>'
  const page = identity(`${script}<template><p>{{ count }}</p></template><style>p{color:red}</style>`)
  const original = page.read()
  fs.writeFileSync(page.file, `${script}<template><p>Count: {{ count }}</p></template><style>p{color:blue}</style>`)
  const changed = page.read()
  assert.equal(changed.scriptHash, original.scriptHash)
  assert.notEqual(changed.templatesHash, original.templatesHash)
})

test('development render patches strip TypeScript expressions for QuickJS', () => {
  const page = identity('<script setup lang="ts">const text: string | null = "hello"</script><template><p>{{ (text as string).toUpperCase() }}</p></template>')
  const result = page.read()
  assert.doesNotThrow(() => new Function(`${result.patches[0].code}\nreturn render`), 'patch must contain executable JavaScript, not TypeScript assertions')
})

test('real external template imports remain explicit errors', () => {
  const page = identity('<template><img src="./missing.png" /></template>')
  assert.throws(page.read, /unsupported external import/)
})
