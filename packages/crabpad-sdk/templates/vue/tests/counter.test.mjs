import assert from 'node:assert/strict'
import { test } from 'node:test'
import { nextCount } from '../src/counter.js'

test('increments the initial count', () => {
  assert.equal(nextCount(0), 1)
})

test('increments the current count on repeated clicks', () => {
  assert.equal(nextCount(nextCount(8)), 10)
})
