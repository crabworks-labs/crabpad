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

const { collectDroppedPaths } = await import('../src/filedrop.ts')

/** 伪 DataTransfer：items/files 两段式构造（目录经 entry.isDirectory 表达） */
function fakeDt({ items = [], files = [] } = {}) {
  return { items, files }
}
function fileItem(path, { directory = false, hasEntry = true } = {}) {
  return {
    kind: 'file',
    webkitGetAsEntry: hasEntry ? () => ({ isDirectory: directory }) : undefined,
    getAsFile: () => (path === null ? null : { name: path.split(/[\\/]/).pop(), path }),
  }
}

test('collectDroppedPaths 收集文件路径并保序', () => {
  const dt = fakeDt({ items: [fileItem('C:\\a.docx'), fileItem('D:\\b.pdf')] })
  assert.deepEqual(collectDroppedPaths(dt), ['C:\\a.docx', 'D:\\b.pdf'])
})

test('目录项剔除；entry API 缺失时保守按文件处理', () => {
  const dt = fakeDt({
    items: [
      fileItem('C:\\dir', { directory: true }),
      fileItem('C:\\no-entry.txt', { hasEntry: false }),
      fileItem('C:\\ok.txt'),
    ],
  })
  assert.deepEqual(collectDroppedPaths(dt), ['C:\\no-entry.txt', 'C:\\ok.txt'])
})

test('非 file 种类（文本拖放等）与缺 path 的项跳过', () => {
  const dt = fakeDt({
    items: [
      { kind: 'string', getAsFile: () => null },
      fileItem(null), // getAsFile null
      { kind: 'file', webkitGetAsEntry: () => null, getAsFile: () => ({ name: 'x' }) }, // 无 path
      fileItem('C:\\real.txt'),
    ],
  })
  assert.deepEqual(collectDroppedPaths(dt), ['C:\\real.txt'])
})

test('重复路径去重', () => {
  const dt = fakeDt({ items: [fileItem('C:\\a.txt'), fileItem('C:\\a.txt')] })
  assert.deepEqual(collectDroppedPaths(dt), ['C:\\a.txt'])
})

test('items 为空时回退 files 列表', () => {
  const dt = fakeDt({ files: [{ name: 'f.md', path: 'E:\\f.md' }, { name: 'g', path: ' ' }] })
  assert.deepEqual(collectDroppedPaths(dt), ['E:\\f.md'])
})
