// The Windhawk import sheet's words: run with `npm test`. Made-up mods.
import assert from 'node:assert/strict'
import { test } from 'node:test'
import { defaultPicks, entryLine, modLine, ordered, pickKey, valueWords, when, type WhMod } from '../src/windhawk.ts'

const change = (path: string, value: unknown, same = false) => ({ path: path.split('.'), value, label: path, now: same ? value : null, same })
const mod: WhMod = {
  id: 'taskbar-icon-size',
  name: 'Taskbar height and icon size',
  version: '1.0',
  on: true,
  unknown: false,
  builtins: ['nightsky-dock'],
  rows: [
    { id: '0:TaskbarHeight', from: ['TaskbarHeight'], was: '56 px', to: change('dock.height', 56), why: '' },
    { id: '1:IconSize', from: ['IconSize'], was: '28 px', to: change('dock.icon', 28, true), why: '' },
    { id: '2:IconSizeSmall', from: ['IconSizeSmall'], was: '16', to: null, why: "Project Night Sky's dock has one icon size" },
  ],
}
const island: WhMod = {
  id: 'dynamic-island-for-windows', name: 'Dynamic Island for Windows', version: '1.0', on: false, unknown: false, builtins: ['nightsky-island'],
  rows: [{ id: '0:Shortcuts.HideShowKey', from: ['Shortcuts.HideShowKey'], was: 'ctrl+shift+i', to: change('controls.map.ctrl+shift+i', 'nightsky:island'), why: '' }],
}

test('Only rows that change something are ticked, and keys wait to be ticked by hand', () => {
  assert.deepEqual([...defaultPicks([mod, island])], ['taskbar-icon-size/0:TaskbarHeight'])
  assert.equal(pickKey(mod, mod.rows[0]), 'taskbar-icon-size/0:TaskbarHeight')
  const { carried, same, not } = ordered(mod.rows)
  assert.deepEqual([carried.length, same.length, not.length], [1, 1, 1])
})

test('Values read as words', () => {
  assert.equal(valueWords(true), 'on')
  assert.equal(valueWords(false), 'off')
  assert.equal(valueWords(['ctrl', 'shift']), 'ctrl, shift')
  assert.equal(valueWords([]), 'none')
  assert.equal(valueWords(''), '(not set)')
  assert.equal(valueWords(420), '420')
})

test('The entry says what was found, and when it last ran', () => {
  const now = new Date(2030, 4, 6, 15, 0).getTime()
  const scan = { installed: true as const, mods: [mod, island], held: {}, record: null }
  assert.equal(entryLine(scan, now), '2 Windhawk mods found, 1 on. See what each setting becomes in Project Night Sky, then pick what to bring over')
  const ran = { ...scan, record: { at: new Date(2030, 4, 6, 9, 0).getTime() / 1000, written: 1, mods: ['taskbar-icon-size'] } }
  assert.equal(entryLine(ran, now), '2 Windhawk mods found, 1 on. Imported today (1 setting); run it again any time')
  assert.equal(when(new Date(2030, 4, 5, 23, 0).getTime(), now), 'yesterday')
  assert.match(when(new Date(2030, 3, 1).getTime(), now), /^on /)
})

test("A mod's line says whether it holds Project Night Sky's feature off", () => {
  const names = { 'nightsky-dock': 'Dock', 'nightsky-island': 'Island' }
  assert.equal(modLine(mod, names), "On in Windhawk, so Project Night Sky's Dock holds off until you turn it off there")
  assert.equal(modLine(island, names), "Off in Windhawk · Project Night Sky's Island stands in for it")
  assert.equal(modLine({ ...island, unknown: true, builtins: [] }, names), 'Off in Windhawk · not one Project Night Sky stands in for')
})
