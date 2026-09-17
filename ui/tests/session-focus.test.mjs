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

const { resolveRestoredActiveIndex } = await import('../src/stores/sessionFocus.ts')

const tabs = (...paths) => paths.map((path) => ({ path }))

test('恢复窗口内的显式打开路径优先于快照 active（双击启动文件定位）', () => {
  // 快照 active=2，启动文件在标签 0 → 激活 0（修复前被抢回 2）
  assert.equal(resolveRestoredActiveIndex(tabs('C:\\a.txt', 'C:\\b.txt', 'C:\\c.txt'), 'C:\\a.txt', 2), 0)
})

test('显式打开路径在标签列末尾（启动文件不在会话中、新建标签）', () => {
  assert.equal(resolveRestoredActiveIndex(tabs('C:\\a.txt', 'C:\\d.txt'), 'C:\\d.txt', 0), 1)
})

test('无显式打开请求 → 回落快照 active', () => {
  assert.equal(resolveRestoredActiveIndex(tabs('C:\\a.txt', 'C:\\b.txt'), null, 1), 1)
})

test('显式路径未命中（极端时序下标签尚未入列）→ 回落快照 active', () => {
  assert.equal(resolveRestoredActiveIndex(tabs('C:\\a.txt', 'C:\\b.txt'), 'C:\\missing.txt', 1), 1)
})

test('快照 active 越界钳位；空标签列 → -1', () => {
  assert.equal(resolveRestoredActiveIndex(tabs('C:\\a.txt'), null, 7), 0)
  assert.equal(resolveRestoredActiveIndex(tabs(), null, 3), -1)
  assert.equal(resolveRestoredActiveIndex(tabs(), 'C:\\a.txt', 0), -1)
})

test('未保存标签（path=null）不被 focusPath 误命中', () => {
  assert.equal(resolveRestoredActiveIndex(tabs(null, 'C:\\a.txt'), 'C:\\a.txt', 0), 1)
})
