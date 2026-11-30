const test = require('node:test')
const assert = require('node:assert/strict')
const { assertControlsMatrix } = require('../helpers/native-matrix.cjs')

const rows = Array.from({ length: 6 }, (_, index) => {
  const suffix = `dark=${index >= 3} dpi=${[1, 1.5, 2][index % 3]}`
  return [
    `controls-native: PASS case=${index} phase=initial ${suffix}`,
    `controls-native: PASS case=${index} phase=complete ${suffix} states/hit/GPU/cleanup`,
  ]
}).flat()
const terminal = 'controls-native: PASS cases=6 Vue/QuickJS/native-CSS/GPU/states'
const files = Array.from({ length: 36 }, (_, index) => `controls-${Math.floor(index / 6)}-${index % 6}.png`)

test('controls gate accepts the exact six theme/DPI cases, both phases, and 36 named frames', () => {
  assert.doesNotThrow(() => assertControlsMatrix([...rows, terminal].join('\n'), files))
})
for (const [name, alter] of [
  ['missing terminal', output => output.replace(terminal, '')],
  ['contradictory terminal', output => output.replace('PASS cases=6', 'PASS cases=5')],
  ['duplicate terminal', output => output + '\n' + terminal],
  ['missing complete phase', output => output.replace(rows[5], '')],
  ['duplicate case hides missing case', output => output.replace(rows[5], rows[3])],
  ['wrong theme', output => output.replace('case=3 phase=complete dark=true', 'case=3 phase=complete dark=false')],
  ['wrong DPI', output => output.replace('case=4 phase=complete dark=true dpi=1.5', 'case=4 phase=complete dark=true dpi=1')],
  ['phase out of order', output => output.replace(rows[0] + '\n' + rows[1], rows[1] + '\n' + rows[0])],
  ['extra unrecognized PASS phase', output => output + '\ncontrols-native: PASS case=0 phase=other'],
  ['failure beside terminal', output => output + '\ncontrols-native: FAIL sample=red'],
]) {
  test(`controls gate rejects ${name}`, () => {
    assert.throws(() => assertControlsMatrix(alter([...rows, terminal].join('\n')), files), /controls matrix/)
  })
}
test('controls gate rejects missing or unexpected frame names, not only a matching count', () => {
  for (const altered of [files.slice(1), [...files.slice(1), 'controls-6-0.png'], [...files, files[0]]]) {
    assert.throws(() => assertControlsMatrix([...rows, terminal].join('\n'), altered), /controls matrix/)
  }
})
