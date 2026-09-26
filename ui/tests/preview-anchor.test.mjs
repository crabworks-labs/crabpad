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

const { lineRatioToScrollTop, scrollTopToLineRatio, measureAnchors } = await import('../src/preview/anchorSync.ts')

test('lineRatio maps endpoints exactly and interpolates linearly between blocks', () => {
  const anchors = [0, 100, 300, 600] // 块高不均（100/200/300）
  const max = 400
  assert.equal(lineRatioToScrollTop(anchors, max, 0), 0, '首行 → 首块顶')
  assert.equal(lineRatioToScrollTop(anchors, max, 1), 400, '末行钳位到 maxScroll（末块 600 超出视口底）')
  // 0.5 → pos=1.5 → 100..300 插值 = 200
  assert.equal(lineRatioToScrollTop(anchors, max, 0.5), 200)
  // 0.25 → pos=0.75 → 0..100 插值 = 75
  assert.equal(lineRatioToScrollTop(anchors, max, 0.25), 75)
})

test('lineRatio clamps out-of-range input and degenerate anchor sets', () => {
  const anchors = [0, 100]
  assert.equal(lineRatioToScrollTop(anchors, 100, -1), 0, '负值钳 0')
  assert.equal(lineRatioToScrollTop(anchors, 100, 2), 100, '超 1 钳 maxScroll')
  assert.equal(lineRatioToScrollTop([], 100, 0.5), 0, '空锚点 = 0')
  assert.equal(lineRatioToScrollTop([50], 100, 0.5), 0, '单锚点 = 0')
})

test('scrollTopToLineRatio inverts lineRatioToScrollTop within block resolution', () => {
  const anchors = [0, 100, 300, 600]
  const max = 400
  // 只采样映射后未触顶的比值（>0.75 会钳位到 max，端点不可逆性质已单独断言）
  for (const ratio of [0, 0.1, 0.25, 0.5, 0.75]) {
    const top = lineRatioToScrollTop(anchors, max, ratio)
    const back = scrollTopToLineRatio(anchors, max, top)
    assert.ok(Math.abs(back - ratio) < 0.01, `round-trip ${ratio} → ${top} → ${back}`)
  }
  // 端点 1 → maxScroll 钳位后不可逆（视口底 ≠ 末块底）——反推得锚点空间真实比值
  const endTop = lineRatioToScrollTop(anchors, max, 1)
  assert.equal(endTop, 400)
  assert.ok(scrollTopToLineRatio(anchors, max, endTop) < 1, '钳位端反推 < 1（数学性质非缺陷）')
})

test('scrollTopToLineRatio clamps and handles degenerate sets', () => {
  assert.equal(scrollTopToLineRatio([], 100, 50), 0)
  assert.equal(scrollTopToLineRatio([0], 100, 50), 0)
  // max=100 落在 0..200 块中点 → 0.25（锚点空间映射，与末块钳位无关）
  assert.equal(scrollTopToLineRatio([0, 200], 100, 999), 0.5, '钳到 max=100 落 0..200 块中点')
  assert.equal(scrollTopToLineRatio([0, 200], 100, -5), 0, '负值钳 0')
})

test('measureAnchors falls back to [0] with no DOM children (node contract)', () => {
  globalThis.HTMLElement ??= class HTMLElement {}
  // node 环境无 HTMLElement：非 DOM 子元素全部过滤 → [0] 兜底（DOM 路径由冒烟覆盖）
  assert.deepEqual(measureAnchors({ children: [] }), [0])
  assert.deepEqual(measureAnchors({ children: [{ offsetTop: 42 }] }), [0])
})
