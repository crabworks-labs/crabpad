import assert from 'node:assert/strict'
import { test } from 'node:test'
import { registerHooks } from 'node:module'
import { existsSync } from 'node:fs'

// Match Vite's extensionless TypeScript imports without adding a test dependency.
registerHooks({
  resolve(specifier, context, nextResolve) {
    if (specifier.startsWith('.') && context.parentURL) {
      const url = new URL(`${specifier}.ts`, context.parentURL)
      if (existsSync(url)) return nextResolve(url.href, context)
    }
    return nextResolve(specifier, context)
  },
})

const { canAddBom, canRemoveBom } = await import('../src/stores/bomRules.ts')
const { parseHostMessage } = await import('../src/bridge/protocol.ts')

test('移除 BOM：仅带 BOM 的常规标签可用', () => {
  assert.equal(canRemoveBom({ encoding: 'UTF-8', bom: true }), true)
  assert.equal(canRemoveBom({ encoding: 'UTF-8', bom: false }), false)
  assert.equal(canRemoveBom({ encoding: 'UTF-8', bom: true, large: true }), false)
  assert.equal(canRemoveBom({ encoding: 'UTF-8', bom: true, sliceOf: {} }), false)
})

test('添加 BOM：无 BOM 且编码有 BOM 概念（GBK 不可）、非大文件/切片', () => {
  assert.equal(canAddBom({ encoding: 'UTF-8', bom: false }), true)
  assert.equal(canAddBom({ encoding: 'UTF-8', bom: true }), false)
  assert.equal(canAddBom({ encoding: 'GBK', bom: false }), false)
  assert.equal(canAddBom({ encoding: 'UTF-16LE', bom: false }), true)
  assert.equal(canAddBom({ encoding: 'UTF-8', bom: false, large: true }), false)
  assert.equal(canAddBom({ encoding: 'UTF-8', bom: false, sliceOf: {} }), false)
})

test('fileOpened/fileLarge/sessionRestore 解析：bom 容缺省（旧宿主归 false）', () => {
  const opened = parseHostMessage({ t: 'fileOpened', path: 'C:/a', text: 'x', encoding: 'UTF-8', format: '纯文本', bom: true })
  assert.equal(opened?.bom, true)
  const openedOld = parseHostMessage({ t: 'fileOpened', path: 'C:/a', text: 'x', encoding: 'UTF-8', format: '纯文本' })
  assert.equal(openedOld?.bom, false)
  const large = parseHostMessage({ t: 'fileLarge', path: 'C:/a', sizeBytes: 9, encoding: 'UTF-8', format: '纯文本', bom: true })
  assert.equal(large?.bom, true)
  const sess = parseHostMessage({ t: 'sessionRestore', session: { tabs: [{ path: 'C:/b', text: 'y', encoding: 'UTF-8', format: '纯文本', dirty: false, bom: true }], active: 0 } })
  assert.equal(sess?.session?.tabs[0]?.bom, true)
  const sessOld = parseHostMessage({ t: 'sessionRestore', session: { tabs: [{ path: 'C:/b', text: 'y', encoding: 'UTF-8', format: '纯文本', dirty: false }], active: 0 } })
  assert.equal(sessOld?.session?.tabs[0]?.bom, false)
})
