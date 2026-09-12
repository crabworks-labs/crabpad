/** 说话人选人候选：buildSpeakerCandidates / filterSpeakerCandidates 纯函数回归
 *（转写段编辑重设计——参会人优先、按名去重、副行拼装、大小写不敏感过滤） */
import assert from 'node:assert/strict'
import { test } from 'node:test'
import { registerHooks } from 'node:module'
import { existsSync } from 'node:fs'

registerHooks({
  resolve(specifier, context, nextResolve) {
    if (specifier.startsWith('.') && context.parentURL) {
      const url = new URL(`${specifier}.ts`, context.parentURL)
      if (existsSync(url)) return nextResolve(url.href, context)
    }
    return nextResolve(specifier, context)
  },
})

const { buildSpeakerCandidates, filterSpeakerCandidates } = await import('../src/meeting/store.ts')
const { parseHostMessage } = await import('../src/bridge/protocol.ts')

const FROM_TRANSCRIPT = '转写中出现'

const participants = [
  { name: '王建国', organization: '市府办', title: '主任', contact: '' },
  { name: '李红', organization: '组织部', title: '科员', contact: '1234' },
]

/** 经宿主 meetingOpenResult 真实线形注入参会人（防纯手工对象与协议形状漂移；
 * 包内其余字段按协议守卫最小合法值补齐） */
function participantsViaProtocol(raw) {
  const msg = {
    t: 'meetingOpenResult',
    ok: true,
    meetingId: '20260912-100000',
    dir: 'C:\\x\\20260912-100000',
    phase: 'done',
    seconds: 120,
    notes: '',
    transcripts: [],
    participants: raw,
    createdAt: 1,
  }
  const parsed = parseHostMessage(msg)
  assert.ok(parsed !== null, 'meetingOpenResult 应通过协议校验')
  return parsed.participants
}

test('候选 = 参会人优先（副行 = 单位 · 职务），转写补充者带标记排后', () => {
  const participants = participantsViaProtocol([
    { name: '王建国', organization: '市府办', title: '主任', contact: '' },
    { name: '李红', organization: '组织部', title: '科员', contact: '1234' },
  ])
  const cands = buildSpeakerCandidates(participants, ['', '王建国', '赵六'], FROM_TRANSCRIPT)
  assert.deepEqual(cands, [
    { name: '王建国', sub: '市府办 · 主任' },
    { name: '李红', sub: '组织部 · 科员' },
    { name: '赵六', sub: FROM_TRANSCRIPT },
  ])
})

test('去重：转写说话人与参会人同名只保留参会人条目；空名与空白名跳过', () => {
  const participants = participantsViaProtocol([
    { name: '王建国', organization: '', title: '', contact: '' },
    { name: '  ', organization: 'x', title: '', contact: '' },
  ])
  const cands = buildSpeakerCandidates(participants, ['王建国', ''], FROM_TRANSCRIPT)
  assert.deepEqual(cands, [{ name: '王建国', sub: '' }])
})

test('过滤：大小写不敏感子串匹配；空白查询 = 全量', () => {
  const cands = [
    { name: 'Wang', sub: 'a' },
    { name: '李红', sub: 'b' },
  ]
  assert.deepEqual(filterSpeakerCandidates(cands, ' wang '), [cands[0]])
  assert.deepEqual(filterSpeakerCandidates(cands, '  '), cands)
  assert.deepEqual(filterSpeakerCandidates(cands, '红'), [cands[1]])
  assert.deepEqual(filterSpeakerCandidates(cands, '不存在'), [])
})
