// The one list of settings: nothing left out, nothing twice, and every link
// there ever was still opens something. Run with `npm test`.
import assert from 'node:assert/strict'
import { test } from 'node:test'
import { readFileSync } from 'node:fs'
import { type Place, PAGES, SETTINGS, met, offBy, pageOf, resolve, same, setting, settingsOn, staysWords, staysYours, subPages, valueWords, written } from '../src/list.ts'
import { find } from '../src/find.ts'
import { PIECES } from '../src/pieces.ts'

const old: string[] = JSON.parse(readFileSync(new URL('./old-links.json', import.meta.url), 'utf8'))

/** The link to a place. */
const routeTo = (p: Place) => (p.which ? `${p.page}/one/${p.which}` : p.id ? `${p.page}#${p.id}` : p.page)

/** The rows of Glass for other apps, which is gone: see-through windows are the theme's own now. */
const GONE = [...Array.from({ length: 12 }, (_, i) => 166 + i), 291]

test('every one of the 302 rows the window had has its place', () => {
  const has = new Set(SETTINGS.flatMap((s) => s.n ?? []))
  const missing = Array.from({ length: 302 }, (_, i) => i + 1).filter((n) => !has.has(n) && !GONE.includes(n))
  assert.deepEqual(missing, [])
})

test('everything you could do that was no setting has its place', () => {
  for (const id of [
    'app.pause', 'app.close', 'app.remove', 'app.update', 'app.file', 'help.welcome', 'help.report', 'help.log', 'backup.export', 'backup.reset', 'changes.list',
    'controls.map', 'dial.keys', 'dial.typing', 'wheels.items', 'usage.list', 'launch.apps', 'launch.games', 'launch.hide', 'apps.list',
    'sound.check', 'start.files_off', 'desktops.list', 'widgets.edit', 'widgets.cutout', 'widgets.fonts', 'widgets.reset', 'keys.admin',
    'appearance.theme', 'themes.aside', 'themes.prompt', 'themes.studio', 'look.save', 'look.back', 'appearance.plain', 'sounds.pack',
    'wallpaper.effect', 'wallpaper_sets', 'wallpaper.history', 'wallpaper.hidden', 'wallpaper.import', 'wallpaper.next_online', 'wallpaper.kept', 'wallpaper_engine.items',
    'lock.try', 'lock.picks', 'mods.list', 'mods.windhawk', 'hooks.coding', 'hooks.powershell', 'extensions',
  ])
    assert.ok(setting(id), `${id} has no place`)
})

test('every setting is on a page there is, once', () => {
  assert.equal(new Set(SETTINGS.map((s) => s.id)).size, SETTINGS.length)
  assert.equal(new Set(PAGES.map((p) => p.id)).size, PAGES.length)
  for (const s of SETTINGS) {
    assert.ok(pageOf(s.page), `${s.id} is on ${s.page}`)
    assert.ok(!s.in || setting(s.in), `${s.id} is inside ${s.in}`)
    for (const need of s.needs ?? []) assert.ok(setting(need.key), `${s.id} waits for ${need.key}, which has no row`)
    if (s.kind === 'own' || s.kind === 'action') assert.ok(s.ui, `${s.id} has nothing to draw it`)
    if (s.kind === 'choice') assert.ok((s.options?.length ?? 0) > 1, `${s.id} has nothing to choose`)
    if (s.kind === 'number') assert.ok(s.min !== undefined && s.max! > s.min, `${s.id} has no range`)
  }
  for (const p of PAGES) {
    assert.ok(!p.main || setting(p.main), `${p.id} is turned on by ${p.main}`)
    assert.ok(p.id === 'home' || settingsOn(p.id).length || subPages(p.id).length, `${p.id} is empty`)
  }
})

test('nothing says the dial where there may be none', () => {
  // These are only shown with one.
  const free = SETTINGS.filter((s) => !s.dial && !pageOf(s.page)!.dial)
  assert.deepEqual(free.filter((s) => /\b(dial|knob)\b/i.test(`${s.title} ${s.about ?? ''}`)).map((s) => s.id), [])
})

test('every old link opens the setting it did', () => {
  for (const link of old) {
    const place = resolve(link)
    assert.ok(place, `${link} opens nothing`)
    assert.ok(pageOf(place.page), `${link} opens ${place.page}`)
  }
  assert.deepEqual(resolve('desktop#Hide the dock'), { page: 'dock/hiding', id: 'dock.hide' })
  // What was about see-through windows opens the glass there is.
  for (const link of ['glass', 'mods#Glass', 'windows/glass', 'glass#Backdrop', 'look/themes#Clear glass']) assert.deepEqual(resolve(link), { page: 'themes', id: 'appearance.glass' }, link)
  // A row nobody knows still opens its page.
  assert.equal(resolve('sound#Something there never was')?.page, 'sound')
  assert.equal(resolve('nowhere#at all'), undefined)
})

test('a link is a name that stays, whatever page it is on', () => {
  for (const s of SETTINGS) assert.deepEqual(resolve(routeTo({ page: s.page, id: s.id })), { page: s.page, id: s.id })
  assert.deepEqual(resolve('dock#dock.hide'), { page: 'dock/hiding', id: 'dock.hide' })
  for (const which of ['VLC media player', 'C#', 'C# and F#', '#1', 'a/b#dock.hide']) assert.deepEqual(resolve(routeTo({ page: 'apps', which })), { page: 'apps', which })
})

test('the words people use find what they mean', () => {
  const first = (q: string) => find(q).settings.slice(0, 3).flatMap((g) => g.items.map((s) => s.id))
  const pages = (q: string) => find(q).settings.map((g) => g.page.split('/')[0])
  assert.ok(pages('taskbar').includes('dock'))
  assert.ok(pages('notch').includes('island'))
  assert.ok(first('screensaver').includes('desk.idle'))
  assert.ok(first('turn off animations').includes('motion.mode'))
  assert.ok(first('dark mode').includes('appearance.mode'))
  assert.ok(first('hide the dock').includes('dock.hide'))
  assert.equal(first('hide the dock')[0], 'dock.hide')
  assert.ok(first('make text bigger').some((id) => id === 'appearance.ui_scale' || id === 'app.large_text'))
  assert.ok(pages('snap').includes('windows'))
  assert.equal(find('qqqzzz').count, 0)
  assert.equal(find('').count, 0)
})

test('the right-click menu is found by any of its names, and old links end on its page', () => {
  const top = (q: string) => find(q).settings[0]?.items[0]?.id
  for (const q of ['right click', 'right-click menu', 'context menu', 'right click menu']) assert.equal(top(q), 'controls.hold_menu', q)
  for (const q of ['right click style', 'right-click menu style', 'context menu style', 'change right click style', 'right click shape', 'hexagons', 'crescent']) assert.equal(top(q), 'appearance.menu', q)
  for (const q of ['hold right click', 'right click only when held']) assert.equal(top(q), 'controls.menu_by_holding', q)
  assert.ok(find('right click').extras.some((e) => e.place.page === 'menu'))
  for (const link of ['home#Hold right-click for the menu', 'start/files#Right-click wheel', 'start/files#controls.hold_menu']) assert.deepEqual(resolve(link), { page: 'menu', id: 'controls.hold_menu' }, link)
  assert.deepEqual(resolve('start/files#appearance.menu'), { page: 'menu', id: 'appearance.menu' })
  assert.equal(top('start style'), 'appearance.start')
  assert.equal(top('alt tab style'), 'appearance.switcher')
})

test('without a dial nothing about it is found', () => {
  assert.ok(find('knob', [], true).count > 0)
  assert.equal(find('knob', [], false).count, 0)
  assert.ok(!find('dial', [], false).extras.some((e) => /dial/i.test(e.title)))
})

test('values are told apart and said as people would', () => {
  assert.ok(same(null, undefined) && same('', null) && same([1, 'a'], [1, 'a']) && !same(0, null) && !same(false, null))
  assert.equal(valueWords(setting('dock.hide'), 'never'), 'Never')
  assert.equal(valueWords(setting('desk.on'), true), 'on')
  assert.ok(met({ key: 'x', why: '', is: ['a', 'b'] }, 'b') && !met({ key: 'x', why: '', not: ['off'] }, 'off'))
})

test('each control of its own is there to be loaded', () => {
  const read = (path: string) => readFileSync(new URL(path, import.meta.url), 'utf8')
  const files = [...read('../src/parts/index.ts').matchAll(/import\('\.\/([\w-]+)'\), '([^']+)'/g)]
  const there = new Set<string>()
  for (const [, file, names] of files) {
    const source = read(`../src/parts/${file}.tsx`)
    for (const name of names.split(' ')) {
      assert.match(source, new RegExp(`export (default )?(function|const) ${name}\\b|export \\{[^}]*\\b${name}\\b`), `${file} has no ${name}`)
      there.add(name)
    }
  }
  const asked = new Set(SETTINGS.map((s) => s.ui).filter((u) => u !== undefined))
  for (const ui of asked) assert.ok(there.has(ui), `nothing draws ${ui}`)
})

test('everyday words put the right setting first', () => {
  const top = (q: string) => find(q).settings[0]?.items[0]?.id
  assert.equal(top('turn off animations'), 'motion.mode')
  assert.equal(top('animations'), 'motion.mode')
  assert.equal(top('reset'), 'backup.reset')
  assert.equal(top('alt tab'), 'island.switcher')
  assert.equal(top('Alt+Tab'), 'island.switcher')
  assert.ok(find('wifi').count > 0 && find('wi-fi').count > 0)
  assert.ok(find('screensaver').settings.some((g) => g.page === 'lock/away'))
})

test('what is emptied is saved as what it means', () => {
  const usual = ['chrome.exe']
  assert.equal(written(setting('settings.browsers'), [], usual), null, 'no browsers at all would stop finding pages')
  assert.deepEqual(written(setting('settings.browsers'), ['zen.exe'], usual), ['zen.exe'])
  assert.equal(written(setting('integrations.calendar.url'), '', ''), null)
  for (const id of ['wallpaper_sources.latitude', 'wallpaper_sources.longitude']) {
    assert.ok(setting(id)!.empty)
    assert.equal(written(setting(id), null, undefined), null)
    assert.equal(written(setting(id), 0, undefined), 0, 'the equator is a place')
  }
})

test('a page put back leaves your lists and what is private', () => {
  const stays = (id: string, value: unknown) => staysYours(setting(id)!, value)
  for (const [id, value] of [['settings.browsers', ['a']], ['start.files_off', []], ['integrations.calendar.url', 'https://x'], ['integrations.obs.password', ''], ['launch.apps', [{}]], ['launch.games', []], ['lock.picks', ['neon']], ['integrations.govee.ips', ['1.2.3.4']], ['wallpaper_sources.folders', ['C:/']]] as [string, unknown][])
    if (setting(id)) assert.ok(stays(id, value), id)
  for (const [id, value] of [['dock.height', 60], ['dock.hide', 'never'], ['motion.snap_keys', ['alt']], ['wallpaper_sources.latitude', 1]] as [string, unknown][]) assert.ok(!stays(id, value), id)
  assert.equal(staysWords([setting('dock.hide_except')!, setting('integrations.calendar.url')!]), 'Your lists and calendar address stay')
  assert.deepEqual(SETTINGS.filter((s) => s.secret && s.kind !== 'own').map((s) => s.id), ['integrations.calendar.url'])
  assert.equal(staysWords([]), '')
})

test('every part a Windhawk mod can stand in for has a name and a page', () => {
  const known = readFileSync(new URL('../../../crates/nightsky-engine/src/windhawk.rs', import.meta.url), 'utf8')
  const ids = new Set([...known.matchAll(/builtins: &\[([^\]]*)\]/g)].flatMap((m) => [...m[1].matchAll(/"([^"]+)"/g)].map((n) => n[1])))
  assert.ok(ids.size > 5)
  for (const id of ids) assert.ok(PAGES.some((p) => p.id === PIECES[id]?.[1]), id)
})
