// The key that goes round one app's windows: known by its place.
import assert from 'node:assert/strict'
import { test } from 'node:test'
import { find } from '../src/find.ts'
import { placeCap, typingKey } from '../src/model.ts'

test('only typing keys will do, by their place', () => {
  for (const code of ['Backquote', 'KeyQ', 'Digit1', 'IntlBackslash', 'Slash', 'BracketRight', 'Quote']) assert.ok(typingKey(code), code)
  for (const code of ['Tab', 'Escape', 'Enter', 'Space', 'ArrowUp', 'F4', 'Delete', 'AltLeft', 'Numpad1', 'IntlRo']) assert.ok(!typingKey(code), code)
})

test('it shows what the key types here', () => {
  assert.equal(placeCap('Backquote'), '`')
  assert.equal(placeCap('KeyQ'), 'Q')
  assert.equal(placeCap('Digit1'), '1')
  assert.equal(placeCap('IntlBackslash'), '\\')
  assert.equal(placeCap('KeyQ', new Map([['KeyQ', 'a']])), 'A')
  assert.equal(placeCap('Backquote', new Map()), '`')
})

test('everyday words find them', () => {
  const ids = (q: string) => find(q).settings.slice(0, 3).flatMap((g) => g.items.map((s) => s.id))
  assert.ok(ids('backtick').includes('switcher.same_app_key'))
  assert.ok(ids('same app').includes('switcher.same_app'))
  assert.ok(ids('hot corner').includes('switcher.corner'))
  assert.ok(ids('task view').includes('switcher.win_tab_shows'))
})
