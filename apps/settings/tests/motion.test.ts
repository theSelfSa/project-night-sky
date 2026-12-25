// Settings stands still exactly when the daemon does: run with `npm test`.
import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import { test } from 'node:test'
import { pageOf, setting } from '../src/list.ts'
import { heldByCalm, isCalm } from '../src/motion.ts'

test('Lively always moves, whatever Windows says', () => {
  for (const animates of [true, false, undefined]) {
    for (const reduced of [true, false]) assert.equal(isCalm('lively', animates, reduced), false)
  }
})

test('Calm never moves', () => {
  for (const animates of [true, false, undefined]) {
    for (const reduced of [true, false]) assert.equal(isCalm('calm', animates, reduced), true)
  }
})

test("Follow Windows is calm while Windows' animation effects are off", () => {
  assert.equal(isCalm('windows', true, false), false)
  assert.equal(isCalm('windows', false, false), true)
  assert.equal(isCalm('windows', true, true), true)
  assert.equal(isCalm('windows', undefined, false), false)
})

test('Before the settings load, Windows decides', () => {
  assert.equal(isCalm(null, undefined, true), true)
  assert.equal(isCalm(null, undefined, false), false)
})

test('the pages calm motion holds say so, by the daemon\'s own word', () => {
  const calm = ['calm motion']
  for (const [page, key] of [['windows/effects', 'builtin.effects'], ['windows/snapping', 'motion.glide']]) {
    assert.ok(pageOf(page) && setting(key), `${page} and ${key} are there`)
    assert.ok(heldByCalm(page, calm, (k) => k === key))
    assert.equal(heldByCalm(page, calm, () => false), '', 'nothing is on, so nothing waits')
    assert.equal(heldByCalm(page, ['Windhawk slick-window-arrangement'], () => true), '')
    assert.equal(heldByCalm(page, undefined, () => true), '')
  }
  assert.equal(heldByCalm('dock', calm, () => true), '')
  const fly = readFileSync(new URL('../../../crates/nightsky-daemon/src/island/fly/mod.rs', import.meta.url), 'utf8')
  assert.match(fly, /held_by\.push\("calm motion"/)
  assert.match(fly, /let flies = !s\.calm/)
})
