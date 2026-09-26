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

const { ENCODINGS, canConvert, canReinterpret } = await import('../src/stores/encRules.ts')
const { centerScrollLeft } = await import('../src/stores/tabScroll.ts')
const { parseHostMessage } = await import('../src/bridge/protocol.ts')

test('ENCODINGS 白名单镜像宿主 src/lang.rs Encoding 枚举（4 编码）', () => {
  assert.deepEqual([...ENCODINGS], ['UTF-8', 'GBK', 'UTF-16LE', 'UTF-16BE'])
})

test('重读：需磁盘来源 + 非大文件/切片 + 目标 ≠ 当前编码', () => {
  const base = { encoding: 'GBK', bom: false, path: 'C:/a.txt' }
  assert.equal(canReinterpret(base, 'UTF-8'), true)
  assert.equal(canReinterpret(base, 'GBK'), false, '当前编码置灰')
  assert.equal(canReinterpret({ ...base, path: null }, 'UTF-8'), false, '未保存标签无重读对象')
  assert.equal(canReinterpret({ ...base, large: true }, 'UTF-8'), false)
  assert.equal(canReinterpret({ ...base, sliceOf: {} }, 'UTF-8'), false)
})

test('转码保存：非大文件/切片 + 目标 ≠ 当前编码；未保存标签可用（随另存生效）', () => {
  const base = { encoding: 'UTF-8', bom: false, path: 'C:/a.txt' }
  assert.equal(canConvert(base, 'GBK'), true)
  assert.equal(canConvert(base, 'UTF-8'), false, '当前编码置灰')
  assert.equal(canConvert({ ...base, path: null }, 'GBK'), true, '未保存可转码')
  assert.equal(canConvert({ ...base, large: true }, 'GBK'), false)
  assert.equal(canConvert({ ...base, sliceOf: {} }, 'GBK'), false)
})

test('centerScrollLeft：居中 delta 计算 + 钳位 ≥0', () => {
  // 溢出场景：容器宽 400（视口系 left=0），标签 left=900 宽 100，当前 scrollLeft=0
  // 目标 = 0 + (900-0) - (400-100)/2 = 900 - 150 = 750
  assert.equal(centerScrollLeft(0, 400, 0, 900, 100), 750)
  // 标签已在视口内靠左：标签 left=50（scrollLeft 后视口系），容器 left=0
  // delta = 50 - 150 = -100 → 当前 200 + (-100) = 100
  assert.equal(centerScrollLeft(200, 400, 0, 50, 100), 100)
  // 未溢出/标签靠左：delta 为负且超过当前值 → 钳位 0
  assert.equal(centerScrollLeft(0, 400, 0, 20, 100), 0)
})

test('fileReopened 解析：bom 容缺省（旧宿主归 false）+ 字段缺失拒', () => {
  const m = parseHostMessage({ t: 'fileReopened', path: 'C:/a', text: 'x', encoding: 'GBK', format: '纯文本', bom: true })
  assert.equal(m?.t, 'fileReopened')
  assert.equal(m?.bom, true)
  const old = parseHostMessage({ t: 'fileReopened', path: 'C:/a', text: 'x', encoding: 'GBK', format: '纯文本' })
  assert.equal(old?.bom, false, '缺省归 false')
  assert.equal(parseHostMessage({ t: 'fileReopened', path: 'C:/a', text: 'x' }), null, '缺 encoding/format 整条拒')
})
