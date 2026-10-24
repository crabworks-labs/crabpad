/** AppInput 校验规则预设（ElementUI rule 观念的极简版）：
 * validate 返回 true 或错误文案；失焦/回车触发，输入中仅用于清除已报错误。
 * 预设文案走 i18n 单源；手机号=中国大陆 11 位移动号，身份证=18 位含 GB 11643 校验码。 */
import { t } from '../i18n'

export interface InputRule {
  validate: (value: string) => true | string
}

const PHONE_RE = /^1[3-9]\d{9}$/
const ID_SHAPE_RE = /^[1-9]\d{5}(18|19|20)\d{2}(0[1-9]|1[0-2])(0[1-9]|[12]\d|3[01])\d{3}[0-9X]$/
const ID_WEIGHTS = [7, 9, 10, 5, 8, 4, 2, 1, 6, 3, 7, 9, 10, 5, 8, 4, 2]
const ID_CODES = '10X98765432'

function idcardCheckDigit(id: string): string {
  let sum = 0
  for (let i = 0; i < 17; i++) sum += Number(id[i]) * ID_WEIGHTS[i]
  return ID_CODES[sum % 11]
}

export const InputRules = {
  required: {
    validate: (v: string) => v.trim() !== '' || t('ai.ruleRequired'),
  },
  phone: {
    validate: (v: string) => v.trim() === '' || PHONE_RE.test(v.trim()) || t('ai.rulePhone'),
  },
  idcard: {
    validate: (v: string) => {
      const s = v.trim().toUpperCase()
      if (s === '') return true
      if (!ID_SHAPE_RE.test(s)) return t('ai.ruleIdcard')
      return idcardCheckDigit(s) === s[17] || t('ai.ruleIdcard')
    },
  },
} satisfies Record<string, InputRule>
