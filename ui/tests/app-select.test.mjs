/**
 * AppSelect 统一性守卫：本仓下拉必须走 ui/src/components/AppSelect.vue（原生
 * <select> 薄壳），不允许页面再写裸 <select>。
 *
 * 这是**静态锁**；行为探针在宿主截图档——`--shot-app-full` 的 meeting-settings
 * 帧断言解析树里同时有 `.app-select` 与 `.app-select__control`，且控件高度达
 * 28 逻辑 px（组件没真渲染就红）。静态锁只负责「不许再长出第 N 份实现」。
 * 跑法：cd ui && npm test（node --test）。
 */
import test from 'node:test'
import assert from 'node:assert/strict'
import { readFileSync, readdirSync, statSync } from 'node:fs'
import { fileURLToPath } from 'node:url'
import { dirname, join, relative } from 'node:path'

const here = dirname(fileURLToPath(import.meta.url))
const srcDir = join(here, '..', 'src')

function vueFiles(dir) {
  const out = []
  for (const name of readdirSync(dir)) {
    const p = join(dir, name)
    if (statSync(p).isDirectory()) out.push(...vueFiles(p))
    else if (name.endsWith('.vue')) out.push(p)
  }
  return out
}

const files = vueFiles(srcDir)
const read = (p) => readFileSync(p, 'utf8')

test('全仓只有 AppSelect.vue 含原生 <select>（禁止页面自写下拉）', () => {
  const withSelect = files.filter((p) => /<select[\s>]/.test(read(p))).map((p) => relative(srcDir, p).replace(/\\/g, '/'))
  assert.deepEqual(withSelect, ['components/AppSelect.vue'], `裸 <select> 残留：${withSelect.join(', ')}`)
})

test('AppSelect 包住原生 select，并向 v-model 与 change 双向发值', () => {
  const src = read(join(srcDir, 'components', 'AppSelect.vue'))
  assert.match(src, /<select[\s>]/, 'AppSelect 内缺原生 <select>')
  assert.match(src, /:value="modelValue"/, '未把 modelValue 落到原生 select')
  assert.match(src, /@change="onChange"/, '未监听原生 change')
  assert.match(src, /emit\('update:modelValue', value\)/, '未回写 v-model')
  assert.match(src, /emit\('change', value\)/, '未把 change 归一成值')
  assert.match(src, /<slot\s*\/>/, '选项插槽缺失（options 由调用方提供）')
})

test('三个使用面都经 AppSelect，且不再自行转 HTMLSelectElement', () => {
  for (const rel of ['components/FindPanel.vue', 'components/SettingsDialog.vue', 'meeting/MeetingSettingsDialog.vue']) {
    const src = read(join(srcDir, rel))
    assert.match(src, /import AppSelect from '\.\.\/components\/AppSelect\.vue'|import AppSelect from '\.\/AppSelect\.vue'/, `${rel}: 未引 AppSelect`)
    assert.match(src, /<AppSelect\b/, `${rel}: 未使用 AppSelect`)
    assert.doesNotMatch(src, /<select[\s>]/, `${rel}: 仍有裸 <select>`)
    assert.doesNotMatch(src, /HTMLSelectElement/, `${rel}: 仍在手工解析 select 事件`)
  }
})
