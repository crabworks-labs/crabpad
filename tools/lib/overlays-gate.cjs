const expectedRows = Array.from({ length: 6 }, (_, index) => {
  const suffix = `dark=${index >= 3} dpi=${[1, 1.5, 2][index % 3]}`
  return ['initial', 'open', 'esc', 'mask', 'slider', 'complete'].map(phase =>
    `overlays-native: PASS case=${index} phase=${phase} ${suffix}${phase === 'complete' ? ' modal/slider/stack/cleanup' : ''}`)
}).flat()
expectedRows.push('overlays-native: PASS cases=6 Vue/QuickJS/native-CSS/GPU/states')
const expectedFrames = Array.from({ length: 36 }, (_, index) =>
  `overlays-${Math.floor(index / 6)}-${index % 6}.png`).sort()

function assertOverlaysMatrix(output, files) {
  const rows = String(output).split(/\r?\n/).filter(line => line.startsWith('overlays-native:'))
  if (JSON.stringify(rows) !== JSON.stringify(expectedRows)) {
    throw new Error(`overlays matrix verdict mismatch: actual=${JSON.stringify(rows)} expected=${JSON.stringify(expectedRows)}`)
  }
  const frames = files.filter(name => /^overlays-.*\.png$/.test(name)).sort()
  if (JSON.stringify(frames) !== JSON.stringify(expectedFrames)) {
    throw new Error(`overlays matrix frame mismatch: actual=${JSON.stringify(frames)} expected=${JSON.stringify(expectedFrames)}`)
  }
}

module.exports = { assertOverlaysMatrix }
