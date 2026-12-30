// A row is dimmed only while the background app really ignores it. Each case
// here says what it does, and where that's read. Run with `npm test`.
import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import { test } from 'node:test'
import { PAGES, SETTINGS, met, offBy, setting, settingsOn } from '../src/list.ts'

const daemon = (file: string) => readFileSync(new URL(`../../../crates/nightsky-daemon/src/${file}`, import.meta.url), 'utf8')
/** With these off and all else on, whether the row can be used. */
const works = (id: string, ...off: string[]) => {
  const s = setting(id)!
  return !offBy(s, (x) => !off.includes(x)) && (s.needs ?? []).every((n) => !off.includes(n.key))
}
const working = (page: string, ...off: string[]) => settingsOn(page).map((s) => s.id).filter((id) => works(id, ...off))

test('moving windows works with snapping at 0', () => {
  assert.deepEqual(working('windows/snapping', 'builtin.snapping').sort(), ['builtin.snapping', 'motion.glide', 'motion.slowdown', 'motion.snap', 'motion.snap_keys', 'motion.win_drag'])
  assert.ok(!works('motion.slowdown', 'motion.glide') && !works('motion.slide_snap', 'motion.glide'))
  const fly = daemon('island/fly/mod.rs')
  assert.match(fly, /glide: s\.glide && !s\.calm/, 'gliding asks nothing of snapping')
  assert.match(daemon('app/window_tools.rs'), /motion\.win_drag && !self\.paused\(\)/)
  assert.match(fly, /d\.ours && grip == arrange::Grip::Move && !keys/, 'the keys count for a window dragged with Win too')
})

test('each window effect can be turned on while the others are off', () => {
  assert.deepEqual(working('windows/effects', 'builtin.effects'), settingsOn('windows/effects').map((s) => s.id))
  assert.match(daemon('island/fly/mod.rs'), /arrive: s\.switch && flies/, 'coming to the front goes by itself')
})

test('what is not only for the island stays while it is off', () => {
  const off = 'island.enabled'
  assert.deepEqual(working('island', off), ['island.enabled', 'island.hide_from_sharing'])
  assert.deepEqual(working('island/shows', off), ['island.lookup', 'island.lookup_address', 'awake.key', 'awake.minutes', 'awake.screen', 'awake.low_battery'])
  assert.deepEqual(settingsOn('island/live').map((s) => s.id).filter((id) => !works(id, off)), ['island.activities_over_full_screen'])
  assert.ok(!works('island.dock_rings', 'island.dock') && !works('island.dock_rings', 'island.activities'))
  // The menus, over the desktop and the dock, take the same privacy.
  assert.match(daemon('island/overlay.rs'), /self\.menu\.show\(m, self\.options\.private\)/)
  assert.match(daemon('app/activities.rs'), /if !\(island\.activities && island\.dock_rings\)/)
})

test("Windows' own keys wait for what they open", () => {
  const start = daemon('app/start.rs')
  assert.match(start, /config\.start\.win_key && config\.island\.enabled/)
  assert.ok(!works('start.win_key', 'island.enabled'))
  assert.ok(works('start.win_key', 'start.button'), "what the dock's Start opens is another thing")
  assert.match(start, /config\.start\.win_a && config\.island\.enabled && config\.island\.dock/)
  for (const gone of ['island.enabled', 'island.dock']) assert.ok(!works('start.win_a', gone) && !works('start.win_n', gone), gone)
  assert.ok(!works('start.win_n', 'start.win_key'))
})

test('the right-click menu is its own, and asks nothing of the island', () => {
  assert.match(daemon('app/context.rs'), /let on = c\.controls\.hold_menu && !self\.paused\(\)/)
  assert.match(daemon('app/drop_ring.rs'), /!c\.controls\.hold_menu \|\| self\.paused\(\)/)
  assert.match(daemon('island/mod.rs'), /let always = .*Show::Menu\(_\)/, 'it shows while the island is off')
  for (const s of settingsOn('menu')) assert.ok(works(s.id, 'island.enabled'), s.id)
  // A key opens it whether or not the button does.
  assert.deepEqual(working('menu', 'controls.hold_menu'), ['controls.hold_menu', 'menu.key', 'appearance.parts.menu', 'appearance.menu', 'menu.how'])
})

test('the lock screen can be tried, and set, before it is on', () => {
  assert.deepEqual(settingsOn('lock').map((s) => s.id).filter((id) => !works(id, 'lock.on')), ['lock.change'])
  assert.ok(works('live.lock_image', 'lock.on'), "it's for when Project Night Sky's own is off")
})

test("what others use stays while the dock or the widgets are off", () => {
  // Incoming calls are read from notifications.
  assert.match(daemon('app/sources.rs'), /island\.activity_calls && island\.notifications/)
  assert.ok(works('island.notifications', 'island.dock'))
  // The clock when you're away, and the lock screen.
  assert.match(daemon('app/mod.rs'), /d\.styles\.get\("clock"\)/)
  for (const id of ['desk.styles.clock', 'desk.hours', 'widgets.cutout']) assert.ok(works(id, 'desk.on'), id)
})

test('hiding the dock: rows wait only for the ways they have no part in', () => {
  const mode = (id: string, hide: string) => (setting(id)!.needs ?? []).every((n) => n.key !== 'dock.hide' || met(n, hide))
  // Full screen puts the dock away in every mode, by the same rules.
  for (const id of ['dock.hide_for', 'dock.hide_each_screen', 'dock.hide_except', 'dock.hide_wait_ms']) for (const hide of ['never', 'always', 'touches', 'maximized']) assert.ok(mode(id, hide), `${id} ${hide}`)
  assert.deepEqual(['never', 'always', 'touches', 'maximized'].map((h) => mode('dock.hide_snapped', h)), [false, false, false, true])
  assert.ok(!mode('dock.task_view_shows', 'never') && mode('dock.task_view_shows', 'always'))
})

test('a page only says it is off when that stops something on it', () => {
  for (const p of PAGES.filter((p) => p.main)) {
    const stopped = settingsOn(p.id).filter((s) => offBy(s, (id) => id !== p.main))
    assert.ok(stopped.every((s) => !s.apart), p.id)
  }
  // Nothing is marked for nothing.
  const free = SETTINGS.filter((s) => s.apart && !offBy({ ...s, apart: false }, () => false))
  assert.deepEqual(free.map((s) => s.id), [])
})
