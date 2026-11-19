// Mathematical CSS contracts, not rectangles copied from either engine.
// A case's viewport is CSS px. The exact expected key set includes root; each
// fixture instance has 2–4 additional empty elements, identified by data-layout-id.
const definitions = [
  ['flex-row-center', { row: [40, 24, 320, 180], 'row-a': [144, 104, 40, 20], 'row-b': [196, 94, 60, 40] }, { row: 'root', 'row-a': 'row', 'row-b': 'row' }],
  ['flex-column-center', { column: [40, 24, 320, 180], 'column-a': [180, 78, 40, 20], 'column-b': [170, 110, 60, 40] }, { column: 'root', 'column-a': 'column', 'column-b': 'column' }],
  ['grid-center', { grid: [40, 24, 320, 180], 'grid-item': [170, 94, 60, 40] }, { grid: 'root', 'grid-item': 'grid' }],
  ['padding-margin-px', { padded: [40, 24, 320, 180], 'padded-item': [93, 42, 60, 40] }, { padded: 'root', 'padded-item': 'padded' }],
  ['margin-auto-block', { block: [40, 24, 320, 180], 'block-item': [170, 24, 60, 40] }, { block: 'root', 'block-item': 'block' }],
  ['margin-auto-flex', { flex: [40, 24, 320, 180], 'flex-left': [40, 24, 40, 20], 'flex-right': [300, 24, 60, 40] }, { flex: 'root', 'flex-left': 'flex', 'flex-right': 'flex' }],
  ['negative-margin', { negative: [40, 24, 320, 180], 'negative-a': [40, 24, 60, 40], 'negative-b': [88, 19, 40, 20] }, { negative: 'root', 'negative-a': 'negative', 'negative-b': 'negative' }],
  ['percentage-padding', { percent: [40, 24, 320, 180], 'percent-item': [56, 56, 60, 40] }, { percent: 'root', 'percent-item': 'percent' }],
  ['percentage-margin', { percent: [40, 24, 320, 180], 'percent-item': [56, 56, 60, 40] }, { percent: 'root', 'percent-item': 'percent' }],
  ['percentage-gap', { percent: [40, 24, 320, 180], 'gap-a': [40, 24, 40, 20], 'gap-b': [112, 24, 60, 40] }, { percent: 'root', 'gap-a': 'percent', 'gap-b': 'percent' }],
  ['align-self-stretch', { stretch: [40, 24, 320, 180], 'stretch-item': [40, 34, 60, 140] }, { stretch: 'root', 'stretch-item': 'stretch' }],
  ['border-box', { sized: [40, 24, 200, 120], 'sized-item': [55, 39, 40, 20] }, { sized: 'root', 'sized-item': 'sized' }],
  ['content-box', { sized: [40, 24, 230, 150], 'sized-item': [55, 39, 40, 20] }, { sized: 'root', 'sized-item': 'sized' }],
  ['border-edges', { bordered: [40, 24, 220, 140], 'bordered-item': [48, 26, 40, 20] }, { bordered: 'root', 'bordered-item': 'bordered' }],
  ['flex-grow', { grow: [40, 24, 320, 180], 'grow-a': [40, 24, 100, 20], 'grow-b': [150, 24, 100, 30], 'grow-c': [260, 24, 100, 40] }, { grow: 'root', 'grow-a': 'grow', 'grow-b': 'grow', 'grow-c': 'grow' }],
  ['em-short-long', { em: [40, 24, 320, 180], 'em-item': [58, 40, 40, 20] }, { em: 'root', 'em-item': 'em' }],
  ['em-long-short', { em: [40, 24, 320, 180], 'em-item': [54, 38, 40, 20] }, { em: 'root', 'em-item': 'em' }],
]

const cases = [960, 480].flatMap((width) => definitions.map(([family, boxes, parents]) => ({
  id: `${family}-${width}`,
  width,
  height: 360,
  expected: {
    root: [0, 0, width, 360],
    ...Object.fromEntries(Object.entries(boxes).map(([id, r]) => [
      id,
      family === 'percentage-padding'
        // Border-box content height floors at zero, so vertical padding may
        // enlarge the used box beyond the authored 180px height.
        ? id === 'percent'
          ? [40, 24, 320, Math.max(180, width * 0.2)]
          : [40 + width * 0.05, 24 + width * 0.1, 60, 40]
        : [...r],
    ])),
  },
  expectedParents: { root: null, ...parents },
})))

const unsupported = [
  { id: 'position-static', reason: 'Static containing-block semantics are not certified by this slice; no passing fixture is substituted.' },
  { id: 'position-fixed', reason: 'Viewport-fixed positioning is outside this empty-box matrix; not silently treated as absolute.' },
  { id: 'calc-percent-size', reason: 'Percentage calc() width/height resolution is not certified; percentage spacing has separate required cases.' },
]

module.exports = { schemaVersion: 1, dpis: [1, 1.5, 2], cases, unsupported }
