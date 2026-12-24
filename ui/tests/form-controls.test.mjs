import { test, describe } from 'node:test'
import assert from 'node:assert/strict'
import { build } from 'esbuild'
import { dirname, join, relative, resolve } from 'node:path'
import { fileURLToPath, pathToFileURL } from 'node:url'
import { existsSync, mkdirSync, mkdtempSync, readFileSync, readdirSync, rmSync, statSync } from 'node:fs'

await describe("Select", () => {
  /**
   * AppSelect（naive NSelect）统一性守卫：本仓下拉一律走 naive `AppSelect`
   * （SDK `crabpad-ui` 别名出口的 NSelect 重命名导出），全仓**禁止**
   * 原生 `<select>`（2026-10-31 用户拍板推翻「宿主 Picker 薄壳」设计，M3.2 的
   * selectInfo/宿主 Picker 通道随之下线为保留未达）。
   *
   * 这是**静态锁**；行为探针在宿主截图档——`--shot-app-full` 的 pick 帧
   * （naive 下拉：点 `.n-base-selection` → chrome 树内 `.n-base-select-menu`）
   * 与 meeting-settings 帧断言 `.n-select`/`.n-base-selection` 在场且高度达标。
   * 静态锁只负责「不许再长出第 N 份实现」。
   * 跑法：cd ui && npm test（node --test）。
   */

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
    // 原生组件出口归 SDK，产品组件统一走标准别名 'crabpad-ui' 引它（深路径已清退）。
    const NATIVE_BARREL = /import \{[^}]*\bAppSelect\b[^}]*\} from 'crabpad-ui'/
    for (const rel of ['components/FindPanel.vue', 'components/SettingsDialog.vue', 'meeting/MeetingSettingsDialog.vue']) {
      const src = read(join(srcDir, rel))
      assert.match(src, NATIVE_BARREL, `${rel}: 未从标准别名 'crabpad-ui' 引 AppSelect`)
      assert.match(src, /<AppSelect\b/, `${rel}: 未使用 AppSelect`)
      assert.match(src, /:options=/, `${rel}: 未用 :options 传选项（naive options 形态）`)
      assert.match(src, /v-model:value=|:value=/, `${rel}: 未绑 value（NSelect 的值通道是 value，不是 modelValue）`)
      assert.match(src, /@update:value=|v-model:value=/, `${rel}: 未走 @update:value 通道（显式监听或 v-model:value 糖）`)
      assert.doesNotMatch(src, /<select[\s>]/, `${rel}: 仍有裸 <select>`)
      assert.doesNotMatch(src, /HTMLSelectElement/, `${rel}: 仍在手工解析 select 事件`)
    }
  })
})

await describe("Form validation", async () => {
  /**
   * AppInput 校验规则预设单测（真跑逻辑，非源码锁）：
   * 手机号=中国大陆 11 位移动号形态；身份证=18 位形态 + GB 11643 加权校验码。
   * 空值一律放行（必填与否由 required 规则另管）。
   * 跑法：ui 的 npm test 在 Node 22（无原生 TS 剥离），用 ui 自带的 esbuild
   * （vite 传递依赖）把 appInputRules.ts 连同 i18n/vue 打成单文件 mjs 落
   * 所选 target/tmp 再 import——与生产同一打包器，避免测试口径漂移。
   */

  const here = dirname(fileURLToPath(import.meta.url))
  const projectRoot = resolve(here, '..', '..')
  const targetDir = resolve(projectRoot, process.env.CARGO_TARGET_DIR || 'target')
  const testTemp = join(targetDir, 'tmp')
  mkdirSync(testTemp, { recursive: true })
  const bundleDir = mkdtempSync(join(testTemp, 'app-input-rules-'))
  const outfile = join(bundleDir, 'rules.bundle.mjs')
  let InputRules
  try {
    await build({
      entryPoints: [join(here, '..', 'src', 'components', 'appInputRules.ts')],
      outfile,
      bundle: true,
      format: 'esm',
      platform: 'node',
      logLevel: 'silent',
    })
    const loaded = await import(pathToFileURL(outfile).href)
    InputRules = loaded.InputRules
  } finally {
    rmSync(bundleDir, { recursive: true, force: true })
  }

  test('required: 空串/纯空白报错，普通值放行', () => {
    assert.equal(InputRules.required.validate(''), '不能为空')
    assert.equal(InputRules.required.validate('   '), '不能为空')
    assert.equal(InputRules.required.validate('张三'), true)
  })

  test('phone: 13x-19x 11 位放行；空值放行；形态错/座机报错', () => {
    assert.equal(InputRules.phone.validate(''), true)
    assert.equal(InputRules.phone.validate('13812345678'), true)
    assert.equal(InputRules.phone.validate('19912345678'), true)
    assert.equal(InputRules.phone.validate(' 13812345678 '), true)
    assert.equal(InputRules.phone.validate('12345678901'), '手机号格式不对')
    assert.equal(InputRules.phone.validate('12812345678'), '手机号格式不对')
    assert.equal(InputRules.phone.validate('01012345678'), '手机号格式不对')
    assert.equal(InputRules.phone.validate('1381234567'), '手机号格式不对')
    assert.equal(InputRules.phone.validate('138123456789'), '手机号格式不对')
  })

  test('参会人对话框：规则挂到姓名/联系方式，提交侧同样拦截', () => {
    const read = (p) => readFileSync(join(here, '..', 'src', 'components', p), 'utf8')
    const manager = read('ParticipantManagerDialog.vue')
    const add = read('ParticipantAddDialog.vue')
    for (const [name, src] of [['管理', manager], ['添加', add]]) {
      assert.match(src, /import \{ InputRules \} from '\.\/appInputRules'/, `${name}：未引规则集`)
      assert.match(src, /v-model="form\.name"[^>]*:rule="InputRules\.required"/, `${name}：姓名未挂 required`)
      assert.match(src, /v-model="form\.contact"[^>]*:rule="InputRules\.phone"/, `${name}：联系方式未挂 phone`)
      // rule 只管输错时的红框+提示；点「添加」不经过 blur 也不会报错，提交侧必须自己拦。
      // 提交侧契约（§6.9 起）：组件 ref 的 validate() 优先、规则集兜底，结果落 contactOk。
      assert.match(
        src,
        /const contactOk =\s*[\s\S]{0,200}?InputRules\.phone\.validate\([^)]*\) === true/,
        `${name}：提交侧未接规则集`,
      )
      assert.match(
        src,
        /if \(!(?:nameOk \|\| !)?contactOk\) return/,
        `${name}：提交侧未拦截非法联系方式`,
      )
    }
    assert.match(
      manager,
      /v-model="drafts\.get\(p\.name\)!\.contact"[^>]*:rule="InputRules\.phone"/,
      '管理：已有参会人的联系方式行未挂 phone',
    )
  })

  test('idcard: 形态+校验码双闸；空值放行；尾码 x 小写可入', () => {
    // 校验码合法的样例（GB 11643 权重算法实算）
    assert.equal(InputRules.idcard.validate('11010519491231002X'), true)
    assert.equal(InputRules.idcard.validate('11010519491231002x'), true)
    assert.equal(InputRules.idcard.validate('440524188001010014'), true)
    // 形态破：月份 13 / 日 32 / 长度 / 校验码不符
    assert.equal(InputRules.idcard.validate('11010519491331002X'), '身份证号格式不对')
    assert.equal(InputRules.idcard.validate('11010519491232002X'), '身份证号格式不对')
    assert.equal(InputRules.idcard.validate('1101051949123100212'), '身份证号格式不对')
    assert.equal(InputRules.idcard.validate('110105194912310021'), '身份证号格式不对')
  })
})
