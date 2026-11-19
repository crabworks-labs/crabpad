const test = require('node:test')
const assert = require('node:assert/strict')
const fs = require('node:fs')
const path = require('node:path')
const file = path.resolve(__dirname, '../native-live-session.cjs')

test('live session admits only bounded observation commands, never synthesized UI operations', () => {
  assert.ok(fs.existsSync(file), 'live measurements need a reproducible parent-only session runner')
  const { command } = require(file)
  for (const op of ['measure', 'idle', 'close']) {
    assert.deepEqual(command({ op, id: 'cycle-20.end' }), { op, id: 'cycle-20.end' })
  }
  for (const value of [null, [], {}, { op: 'measure' }, { op: 'click', id: 'x' },
    { op: 'measure', id: '../x' }, { op: 'measure', id: 'a'.repeat(65) },
    { op: 'measure', id: 'x', code: 'arbitrary script' }, { op: 'idle', id: 'x', interval: 0 }]) {
    assert.throws(() => command(value), /Invalid live observation command/)
  }
})
