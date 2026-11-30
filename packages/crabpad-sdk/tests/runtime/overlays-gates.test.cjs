const test = require('node:test')
const assert = require('node:assert/strict')
const { assertOverlaysMatrix } = require('../helpers/native-matrix.cjs')

const rows = Array.from({ length: 6 }, (_, index) => {
  const suffix = `dark=${index >= 3} dpi=${[1, 1.5, 2][index % 3]}`
  return ['initial', 'open', 'esc', 'mask', 'slider', 'complete'].map(phase =>
    `overlays-native: PASS case=${index} phase=${phase} ${suffix}${phase === 'complete' ? ' modal/slider/stack/cleanup' : ''}`)
}).flat()
const terminal = 'overlays-native: PASS cases=6 Vue/QuickJS/native-CSS/GPU/states'
const files = Array.from({ length: 36 }, (_, index) => `overlays-${Math.floor(index / 6)}-${index % 6}.png`)

test('overlays gate accepts the exact six theme/DPI cases, all phases, and 36 named frames', () => {
  assert.doesNotThrow(() => assertOverlaysMatrix([...rows, terminal].join('\n'), files))
})
for (const [name, alter] of [
  ['missing terminal', output => output.replace(terminal, '')],
  ['contradictory terminal', output => output.replace('PASS cases=6', 'PASS cases=5')],
  ['duplicate terminal', output => output + '\n' + terminal],
  ['missing complete phase', output => output.replace(rows[5], '')],
  ['duplicate phase hides missing phase', output => output.replace(rows[5], rows[4])],
  ['wrong theme', output => output.replace('case=3 phase=complete dark=true', 'case=3 phase=complete dark=false')],
  ['wrong DPI', output => output.replace('case=4 phase=complete dark=true dpi=1.5', 'case=4 phase=complete dark=true dpi=1')],
  ['phase out of order', output => output.replace(rows[0] + '\n' + rows[1], rows[1] + '\n' + rows[0])],
  ['extra unrecognized PASS phase', output => output + '\noverlays-native: PASS case=0 phase=other'],
  ['failure beside terminal', output => output + '\noverlays-native: FAIL sample=red'],
]) {
  test(`overlays gate rejects ${name}`, () => {
    assert.throws(() => assertOverlaysMatrix(alter([...rows, terminal].join('\n')), files), /overlays matrix/)
  })
}
test('overlays gate rejects missing, duplicate, and unexpected frame names, not only a matching count', () => {
  for (const altered of [files.slice(1), [...files.slice(1), 'overlays-6-0.png'], [...files, files[0]]]) {
    assert.throws(() => assertOverlaysMatrix([...rows, terminal].join('\n'), altered), /overlays matrix/)
  }
})
