const expectedRows = Array.from({ length: 6 }, (_, index) => {
  const suffix = `dark=${index >= 3} dpi=${[1, 1.5, 2][index % 3]}`
  return [
    `controls-native: PASS case=${index} phase=initial ${suffix}`,
    `controls-native: PASS case=${index} phase=complete ${suffix} states/hit/GPU/cleanup`,
  ]
}).flat()
expectedRows.push('controls-native: PASS cases=6 Vue/QuickJS/native-CSS/GPU/states')
const expectedFrames = Array.from({ length: 36 }, (_, index) =>
  `controls-${Math.floor(index / 6)}-${index % 6}.png`).sort()

function assertControlsMatrix(output, files) {
  const rows = String(output).split(/\r?\n/).filter(line => line.startsWith('controls-native:'))
  if (JSON.stringify(rows) !== JSON.stringify(expectedRows)) {
    throw new Error(`controls matrix verdict mismatch: actual=${JSON.stringify(rows)} expected=${JSON.stringify(expectedRows)}`)
  }
  const frames = files.filter(name => /^controls-.*\.png$/.test(name)).sort()
  if (JSON.stringify(frames) !== JSON.stringify(expectedFrames)) {
    throw new Error(`controls matrix frame mismatch: actual=${JSON.stringify(frames)} expected=${JSON.stringify(expectedFrames)}`)
  }
}

module.exports = { assertControlsMatrix }
