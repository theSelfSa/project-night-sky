// The wait before the wallpaper changes on its own: the choices run from 30
// seconds to a day, your own number never goes past them, and a rotation
// saved in minutes reads back the same.
import assert from 'node:assert/strict'
import { test } from 'node:test'
import { EVERY, LONGEST, SHORTEST, asOwn, everyOf, ownSeconds } from '../src/interval.ts'

test('the choices run from 30 seconds to a day', () => {
  assert.deepEqual(EVERY.map((e) => e.value), [30, 60, 300, 900, 1800, 3600, 10_800, 21_600, 43_200, 86_400])
  assert.equal(EVERY[0].value, SHORTEST)
  assert.equal(EVERY.at(-1)!.value, LONGEST)
})

test('your own number stays between them', () => {
  assert.equal(ownSeconds(45, 'seconds'), 45)
  assert.equal(ownSeconds(10, 'seconds'), 30)
  assert.equal(ownSeconds(2, 'hours'), 7200)
  assert.equal(ownSeconds(48, 'hours'), 86_400)
  assert.equal(ownSeconds(Number.NaN, 'minutes'), 30)
  assert.deepEqual(asOwn(7200), { n: 2, unit: 'hours' })
  assert.deepEqual(asOwn(420), { n: 7, unit: 'minutes' })
  assert.deepEqual(asOwn(45), { n: 45, unit: 'seconds' })
})

test('a rotation in minutes or seconds', () => {
  assert.equal(everyOf({ minutes: 20 }), 1200)
  assert.equal(everyOf({ minutes: 20, seconds: 45 }), 45)
  assert.equal(everyOf({ minutes: 20, seconds: 5 }), 30)
})
