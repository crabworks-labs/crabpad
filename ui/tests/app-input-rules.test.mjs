/**
 * AppInput 校验规则预设单测（真跑逻辑，非源码锁）：
 * 手机号=中国大陆 11 位移动号形态；身份证=18 位形态 + GB 11643 加权校验码。
 * 空值一律放行（必填与否由 required 规则另管）。
 * 跑法：ui 的 npm test 在 Node 22（无原生 TS 剥离），用 ui 自带的 esbuild
 * （vite 传递依赖）把 appInputRules.ts 连同 i18n/vue 打成单文件 mjs 落
 * 所选 target/tmp 再 import——与生产同一打包器，避免测试口径漂移。
 */
import test from 'node:test'
import assert from 'node:assert/strict'
import { mkdirSync, readFileSync } from 'node:fs'
import { build } from 'esbuild'
import { fileURLToPath, pathToFileURL } from 'node:url'
import { dirname, join, resolve } from 'node:path'

const here = dirname(fileURLToPath(import.meta.url))
const projectRoot = resolve(here, '..', '..')
const targetDir = resolve(projectRoot, process.env.CARGO_TARGET_DIR || 'target')
const testTemp = join(targetDir, 'tmp')
mkdirSync(testTemp, { recursive: true })
const outfile = join(testTemp, 'app-input-rules.test.bundle.mjs')

const bundleUrl = await build({
  entryPoints: [join(here, '..', 'src', 'components', 'appInputRules.ts')],
  outfile,
  bundle: true,
  format: 'esm',
  platform: 'node',
  logLevel: 'silent',
}).then(() => pathToFileURL(outfile).href)

const { InputRules } = await import(bundleUrl)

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
