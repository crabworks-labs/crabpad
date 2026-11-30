const test = require('node:test')
const assert = require('node:assert/strict')

test('JavaScript table specificity mirrors CSS functional pseudo maximum, not dot-count approximations', async () => {
  const { specOf, chainCode } = await import('../../crabpad/tools/vue-nativec/tbl.mjs')
  const compound = (pseudos, tag = '') => ({tag,id:'',classes:[],attrs:[],pseudos,pseudoElements:[],combinator:''})
  for (const [pseudo, expected] of [[':is(#id,.a)',1_000_000],[':not(div.a)',1_001],[':where(#id,.a)',0],[':is(.a.b,.c)',2_000]]) {
    assert.equal(specOf([compound([pseudo])]),expected,pseudo)
  }
  assert.equal(chainCode([compound([':is(.a,.b)'])]),',,,,:is(.a%2C.b),,','list comma is not a compound field delimiter')
})
