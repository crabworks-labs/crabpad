/**
 * AppSelect（naive NSelect）统一性守卫：本仓下拉一律走 naive `AppSelect`
 * （ui/src/components/native/index.ts 的 NSelect 重命名导出），全仓**禁止**
 * 原生 `<select>`（2026-10-31 用户拍板推翻「宿主 Picker 薄壳」设计，M3.2 的
 * selectInfo/宿主 Picker 通道随之下线为保留未达）。
 *
 * 这是**静态锁**；行为探针在宿主截图档——`--shot-app-full` 的 pick 帧
 * （naive 下拉：点 `.n-base-selection` → chrome 树内 `.n-base-select-menu`）
 * 与 meeting-settings 帧断言 `.n-select`/`.n-base-selection` 在场且高度达标。
 * 静态锁只负责「不许再长出第 N 份实现」。
 * 跑法：cd ui && npm test（node --test）。
 */
import test from 'node:test'
import assert from 'node:assert/strict'
import { readFileSync, readdirSync, statSync, existsSync } from 'node:fs'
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

test('全仓无原生 <select>（下拉一律 naive AppSelect，薄壳已删）', () => {
  const withSelect = files.filter((p) => /<select[\s>]/.test(read(p))).map((p) => relative(srcDir, p).replace(/\\/g, '/'))
  assert.deepEqual(withSelect, [], `裸 <select> 残留：${withSelect.join(', ')}`)
  assert.equal(existsSync(join(srcDir, 'components', 'AppSelect.vue')), false, 'AppSelect.vue 薄壳应已删除（naive 版在 components/native）')
})

test('三个使用面都走 native 出口的 AppSelect（NSelect 语义：v-model:value / :options / @update:value）', () => {
  for (const rel of ['components/FindPanel.vue', 'components/SettingsDialog.vue', 'meeting/MeetingSettingsDialog.vue']) {
    const src = read(join(srcDir, rel))
    assert.match(src, /import \{[^}]*\bAppSelect\b[^}]*\} from '\.\.\/components\/native'|import \{[^}]*\bAppSelect\b[^}]*\} from '\.\/native'/, `${rel}: 未从 components/native 引 AppSelect`)
    assert.match(src, /<AppSelect\b/, `${rel}: 未使用 AppSelect`)
    assert.match(src, /:options=/, `${rel}: 未用 :options 传选项（naive options 形态）`)
    assert.match(src, /v-model:value=|:value=/, `${rel}: 未绑 value（NSelect 的值通道是 value，不是 modelValue）`)
    assert.match(src, /@update:value=|v-model:value=/, `${rel}: 未走 @update:value 通道（显式监听或 v-model:value 糖）`)
    assert.doesNotMatch(src, /<select[\s>]/, `${rel}: 仍有裸 <select>`)
    assert.doesNotMatch(src, /HTMLSelectElement/, `${rel}: 仍在手工解析 select 事件`)
  }
})
