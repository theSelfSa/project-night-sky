import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import { test } from 'node:test'
import { changeWords, saidOf } from '../src/history.ts'
import { SETTINGS, nameOf, setting, settingsOn } from '../src/list.ts'
import { bodyOf, deskOf } from '../src/minidesk.ts'

const listed = (id: string, to: unknown, usual: unknown = null) => {
  const { title, to: became } = changeWords({ id: 1, at: 0, what: '', items: [{ path: id.split('.'), from: null, to }] }, () => usual)
  return `${title}: ${became}`
}

test('a change reads the same in the message and in the list', () => {
  assert.equal(listed('appearance.pointers', true), 'Mouse pointers: on')
  assert.equal(listed('dock.height', 60), 'Dock, height: 60 px')
  assert.equal(listed('dock.height', null, 50), 'Dock, height: 50 px', 'put back, it says what it is again')
  for (const s of SETTINGS.filter((s) => s.kind !== 'action')) {
    for (const value of [true, false, 3000, 'x', null, ...(s.options ?? []).map(([v]) => v)]) {
      assert.equal(listed(s.id, value, 'usual'), saidOf(s, value ?? 'usual'), s.id)
    }
  }
})

test('what was done keeps its own words', () => {
  const { title, to } = changeWords({ id: 1, at: 0, what: 'Apps ring: Spotify added', items: [{ path: ['launch', 'apps'], from: [], to: [] }] }, () => null)
  assert.equal(`${title}: ${to}`, 'Apps ring: Spotify added')
})

test('away from its page, no two settings have the same name', () => {
  const kept = SETTINGS.filter((s) => s.kind !== 'action')
  const names = new Map<string, string>()
  for (const s of kept) {
    assert.equal(names.get(nameOf(s).toLowerCase()), undefined, `${s.id} and ${names.get(nameOf(s).toLowerCase())} are both "${nameOf(s)}"`)
    names.set(nameOf(s).toLowerCase(), s.id)
    assert.notEqual(s.alone, s.title, s.id)
  }
  assert.equal(nameOf(setting('appearance.glass')!), 'Glass', 'the page is only added when the name needs it')
})

test('what a page is for comes first on it', () => {
  assert.equal(settingsOn('keys')[0].id, 'controls.map')
  assert.deepEqual(settingsOn('keys').filter((s) => s.place === 'after').map((s) => s.id), ['previous', 'next', 'pick', 'back'].map((k) => `controls.wheel.${k}`))
  assert.equal(settingsOn('wheels').find((s) => !s.more && !s.place)?.id, 'wheels.items')
})

test('a theme’s small desktop has the shapes Project Night Sky has, whatever the theme leaves out', () => {
  const forms = /pub enum Form[^{]*\{([^}]*)\}/.exec(readFileSync(new URL('../../../crates/nightsky-theme/src/catalog.rs', import.meta.url), 'utf8'))![1]
  const named = [...forms.matchAll(/^\s*([A-Z]\w+),/gm)].map((m) => m[1].toLowerCase())
  assert.deepEqual(named.sort(), ['clamp', 'elbow', 'shutter', 'vee'])
  assert.equal(new Set(named.map((f) => bodyOf(f as 'clamp', 100, 20))).size, 4)
  const bare = deskOf({ panel: '#FFFFFF', ink: '#000000', signal: '#2F6FD8' })
  assert.deepEqual([bare.island, bare.light, bare.islandBody], ['clamp', true, '#FFFFFF'])
})
