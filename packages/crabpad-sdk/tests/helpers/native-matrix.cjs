'use strict'

const dpiLevels = [1, 1.5, 2]
const themeLevels = [false, true]
const expectedRun = 'Vue/QuickJS/native-CSS/GPU/states'

function nativeMatrix(name, phases, completionChecks) {
  const sampleCount = themeLevels.length * dpiLevels.length
  const expectedRows = themeLevels.flatMap((dark, theme) => dpiLevels.flatMap((dpi, scale) => {
    const sample = theme * dpiLevels.length + scale
    return phases.map(phase => {
      const checks = phase === 'complete' ? ` ${completionChecks}` : ''
      return `${name}-native: PASS case=${sample} phase=${phase} dark=${dark} dpi=${dpi}${checks}`
    })
  }))
  expectedRows.push(`${name}-native: PASS cases=${sampleCount} ${expectedRun}`)
  const expectedFrames = Array.from({ length: sampleCount }, (_, sample) =>
    Array.from({ length: 6 }, (_, frame) => `${name}-${sample}-${frame}.png`)).flat().sort()
  const frameName = new RegExp(`^${name}-.*\\.png$`)

  return function assertMatrix(output, files) {
    const rows = String(output).split(/\r?\n/).filter(line => line.startsWith(`${name}-native:`))
    if (JSON.stringify(rows) !== JSON.stringify(expectedRows)) {
      throw new Error(`${name} matrix verdict mismatch: actual=${JSON.stringify(rows)} expected=${JSON.stringify(expectedRows)}`)
    }
    const frames = files.filter(file => frameName.test(file)).sort()
    if (JSON.stringify(frames) !== JSON.stringify(expectedFrames)) {
      throw new Error(`${name} matrix frame mismatch: actual=${JSON.stringify(frames)} expected=${JSON.stringify(expectedFrames)}`)
    }
  }
}

module.exports = {
  assertControlsMatrix: nativeMatrix('controls', ['initial', 'complete'], 'states/hit/GPU/cleanup'),
  assertOverlaysMatrix: nativeMatrix('overlays', ['initial', 'open', 'esc', 'mask', 'slider', 'complete'], 'modal/slider/stack/cleanup'),
}
