import assert from 'node:assert/strict'
import { existsSync, readFileSync } from 'node:fs'
import { test } from 'node:test'
import { DESIGNS, chosen, clicked, picked, says, standing, type LockModel } from '../src/lock.ts'

const read = (path: string) => readFileSync(new URL(path, import.meta.url), 'utf8')
const lock = (over: Partial<LockModel>): LockModel => ({ on: true, designs: 'theme', picks: [], change: 'lock', behind: 'design', weather: true, song: true, meeting: true, battery: true, ...over })
const SUIT = { name: 'Mobile Suit', design: 'hatch' }

test('the designs are the ones that can be drawn, in the same order, each with its picture', () => {
  const rust = read('../../../crates/nightsky-lockart/src/lib.rs')
  const names = rust.slice(rust.indexOf('pub enum Design {'), rust.indexOf('}', rust.indexOf('pub enum Design {'))).match(/^ {4}(\w+),/gm)!.map((n) => n.trim().replace(',', ''))
  assert.equal(names.length, 12)
  assert.deepEqual(DESIGNS.map((d) => d.name), names)
  for (const d of DESIGNS) {
    assert.equal(d.id, d.name.toLowerCase())
    assert.ok(existsSync(new URL(`../src/lock/${d.id}.jpg`, import.meta.url)), d.id)
  }
})

test('a click starts from the theme with that one, adds, takes away, and keeps the last', () => {
  assert.deepEqual(clicked(lock({}), 'neon'), ['neon'])
  assert.deepEqual(clicked(lock({ designs: 'picks', picks: ['neon'] }), 'depth'), ['depth', 'neon'])
  assert.equal(clicked(lock({ designs: 'picks', picks: ['neon'] }), 'neon'), null)
  assert.equal(clicked(lock({ designs: 'all' }), 'neon')!.length, 11)
})

test('a click says what it did', () => {
  assert.equal(picked(true, ['dial', 'neon'], 'neon'), 'Neon is on your next lock')
  assert.equal(picked(true, ['dial'], 'neon'), 'Neon is out')
  assert.equal(picked(false, ['neon'], 'neon'), 'Neon is in')
})

test('the sentence says what will happen', () => {
  assert.equal(says(lock({}), SUIT), 'Your theme is Mobile Suit, so you get Hatch. Change theme and the lock screen changes with it.')
  assert.equal(says(lock({ designs: 'picks', picks: ['dial'] }), SUIT), 'Always Dial.')
  assert.equal(says(lock({ designs: 'picks', picks: ['paper', 'hatch', 'gone', 'neon'], change: 'day' }), SUIT), 'A different one every day, from Hatch, Paper and Neon.')
  assert.equal(says(lock({ designs: 'all' }), SUIT), 'A different one every time you lock, from all twelve.')
  assert.deepEqual(chosen(lock({ designs: 'picks' }), 'hatch'), ['hatch'], 'none picked is the theme’s, as in the background app')
})

test('a lock screen that is not running says so', () => {
  const lines = (['off', 'on', 'stopped', 'other', 'update'] as const).map((s) => standing(true, s))
  assert.equal(new Set(lines).size, 5)
  assert.match(standing(false, 'off'), /administrator approval once/)
})
