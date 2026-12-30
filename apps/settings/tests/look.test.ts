import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import { test } from 'node:test'
import { resolve, settingsOn } from '../src/list.ts'
import { CLEAR, FROSTED, coloured, glassAt, glassOf, keepable, listed, lookWords, seen, wearing, type Worn } from '../src/lookrules.ts'

const read = (path: string) => readFileSync(new URL(path, import.meta.url), 'utf8')

test('every part of a look can be picked from another theme', () => {
  const rust = read('../../../crates/nightsky-theme/src/look.rs')
  const { settings } = JSON.parse(read('../src/settings.json')) as { settings: { id: string }[] }
  const known = [...rust.slice(rust.indexOf('LAYERS'), rust.indexOf('];')).matchAll(/\("(\w+)", "([\w ]+)"\)/g)].map((m) => m[1])
  const offered = settings.map((s) => s.id).filter((id) => id.startsWith('appearance.layers.')).map((id) => id.split('.')[2])
  assert.equal(known.length, 7)
  assert.deepEqual(offered, known)
})

test('a theme brings all of itself, and what it took the place of can be kept', () => {
  const both = ['dark', 'light']
  const matching: Worn = { theme: 'sortie', colour: 'wallpaper', colour_all: true, mode: 'wallpaper', layers: { motion: 'bridge' }, font: 'Outfit' }
  // Matching the wallpaper made every theme look the same: the theme's own colours come with it.
  assert.deepEqual(wearing(false, matching, 'dusk', ['light']), { theme: 'dusk', colour: null, colour_all: false, layers: {}, mode: null })
  assert.deepEqual(keepable(matching).map((k) => k.label), ['Keep the wallpaper’s colours', 'Keep my mix'])
  assert.deepEqual({ ...matching, ...wearing(false, matching, 'dusk', ['light']), ...keepable(matching)[0].patch, layers: matching.layers }, { ...matching, theme: 'dusk' })
  // Light or dark stays as chosen, unless the theme comes only the other way.
  assert.equal(wearing(false, { mode: 'dark' }, 'washi', both).mode, 'dark')
  assert.equal(wearing(false, { mode: 'dark' }, 'dusk', ['light']).mode, null)
  assert.equal(wearing(false, { mode: 'hours' }, 'washi', both).mode, 'hours')
  // A part that keeps its look stays one way: what it was, or the only way there is.
  assert.equal(wearing(true, { mode: 'dark' }, 'dusk', ['light']).mode, 'light')
  assert.equal(wearing(true, { mode: 'light' }, 'washi', both).mode, 'light')
  assert.deepEqual(keepable({ theme: 'washi' }), [])
})

test('colours from somewhere else change everything, and go again without a trace', () => {
  assert.deepEqual(coloured(false, {}, 'wallpaper'), { colour: 'wallpaper', colour_all: true, mode: 'wallpaper' })
  assert.deepEqual(coloured(true, { mode: 'dark' }, 'wallpaper'), { colour: 'wallpaper', colour_all: true })
  assert.deepEqual(coloured(false, { colour: 'wallpaper', colour_all: true, mode: 'wallpaper' }, 'theme'), { colour: null, colour_all: false, mode: null })
  assert.deepEqual(coloured(false, { colour: '#112233', colour_all: false }, '#445566'), { colour: '#445566', colour_all: false })
  assert.equal(coloured(false, {}, 'cover').colour_all, false)
})

test('a look is said in a few words', () => {
  assert.equal(lookWords({}, 'Dusk'), 'Dusk in its own colours')
  assert.equal(lookWords({ colour: 'wallpaper', colour_all: true, mode: 'wallpaper' }, 'Dusk'), 'Dusk in the wallpaper’s colours')
  assert.equal(lookWords({ colour: '#72262C', colour_all: true, mode: 'dark', font: 'Outfit' }, 'Graphite'), 'Graphite in one colour, always dark, in Outfit')
  assert.equal(listed(['the dock', 'the island', 'Start']), 'the dock, the island and Start')
})

test('glass is solid, frosted or clear, or anything between, as the themes have it', () => {
  const rust = read('../../../crates/nightsky-theme/src/glass.rs')
  const [frosted, clear] = ['FROSTED', 'CLEAR'].map((name) => Number(new RegExp(`pub const ${name}: f32 = ([\\d.]+)`).exec(rust)![1]))
  assert.deepEqual([FROSTED, CLEAR], [frosted, clear])
  assert.deepEqual([seen({}), seen({ glass: 'solid' }), seen({ glass: 'frosted' }), seen({ glass: 'clear' }), seen({ glass: 0.7 })], [null, 0, FROSTED, CLEAR, 0.7])
  // The switch only Graphite had.
  assert.deepEqual([seen({ glass: true }), seen({ glass: true, theme: 'washi' })], [CLEAR, null])
  assert.deepEqual([0, 0.3, FROSTED, 0.8, CLEAR, 0.95].map(glassOf), ['solid', 'frosted', 'frosted', 'clear', 'clear', 'clear'])
  assert.deepEqual([0, 0.55, 0.7, 0.88].map(glassAt), ['solid', 'frosted', 0.7, 'clear'])
  assert.equal(lookWords({ glass: 'clear', mode: 'dark' }, 'Washi'), 'Washi in its own colours, as clear glass, always dark')
  // It is about you and your screen: another theme leaves it as it is.
  assert.ok(!('glass' in wearing(false, { glass: 'clear' }, 'dusk', ['light'])))
})

test('everything about the look is on the one page, whatever link leads there', () => {
  for (const id of ['appearance.colour', 'appearance.colour_all', 'look.match', 'appearance.mode', 'appearance.light_from', 'appearance.dark_from', 'appearance.mode_windows', 'appearance.font', 'look.parts']) assert.equal(resolve(`themes#${id}`)?.page, 'themes', id)
  for (const old of ['themes/colours', 'themes/parts', 'look/vibes']) assert.deepEqual(resolve(old), { page: 'themes' }, old)
  // Each is drawn there under its name, so a link and the search find it.
  const drawn = read('../src/heroes/looks.tsx')
  for (const { id } of settingsOn('themes').filter((s) => s.top)) assert.match(drawn, new RegExp(`[" '\`]${id.replace('.', '\\.')}[" '\`]`), id)
})

test('every part that can keep its own look has its row, on a page there is', async () => {
  const rust = read('../../../crates/nightsky-daemon/src/island/looks.rs')
  const known = [...rust.slice(rust.indexOf('fn id('), rust.indexOf('pub struct Looks')).matchAll(/=> "(\w+)"/g)].map((m) => m[1]).sort()
  const { settings, pages } = JSON.parse(read('../src/settings.json')) as { settings: { id: string; page: string }[]; pages: { id: string }[] }
  const rows = settings.filter((s) => s.id.startsWith('appearance.parts.'))
  assert.equal(known.length, 6)
  assert.deepEqual(rows.map((s) => s.id.split('.')[2]).sort(), known)
  // And the app's own list of them, with where each one is.
  const listed = [...read('../src/own.ts').matchAll(/\{ id: '(\w+)', page: '([\w/-]+)'/g)].map((m) => [m[1], m[2]])
  assert.deepEqual(listed.sort(), rows.map((s) => [s.id.split('.')[2], s.page]).sort())
  for (const [, page] of listed) assert.ok(pages.some((p) => p.id === page))
})
