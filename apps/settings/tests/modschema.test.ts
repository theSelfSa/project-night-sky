// A mod's generated page shows what Project Night Sky will use: run with `npm test`.
// The schema below is focus-chime's (examples/mods), as Rust serialises it.
import assert from 'node:assert/strict'
import { test } from 'node:test'
import { appFits, colourFits, fitNumber, statusLine, valueOf, visible, type Field, type ModInfo, type ModStatus } from '../src/modschema.ts'

const fields: Field[] = [
  { key: 'apps', type: 'app_list', label: 'Apps', help: '', max: 50, default: ['Code.exe'], show_if: null },
  { key: 'look', type: 'heading', label: 'How it shows', help: '', default: null, show_if: null },
  { key: 'style', type: 'choice', label: 'Show it as', help: '', options: [{ value: 'chip', label: 'A chip' }, { value: 'notice', label: 'A notice' }], default: 'chip', show_if: null },
  { key: 'with_title', type: 'bool', label: 'Add the title', help: '', default: false, show_if: { key: 'style', equals: 'notice' } },
  { key: 'quiet_ms', type: 'number', label: 'Quiet', help: '', min: 0, max: 5000, step: 100, unit: 'ms', integer: true, default: 600, show_if: null },
  { key: 'words', type: 'text', label: 'Words', help: '', max_length: 60, multiline: false, placeholder: '', default: '', show_if: { key: 'quiet_ms', not: 0 } },
  { key: 'tint', type: 'colour', label: 'Tint', help: '', alpha: true, default: '#000000', show_if: { key: 'style', in: ['chip'] } },
  { key: 'deep', type: 'bool', label: 'Deep', help: '', default: false, show_if: { key: 'with_title', equals: true } },
]

test('Show-if follows the stored values, then the defaults', () => {
  assert.equal(visible(fields, 'with_title', {}), false)
  assert.equal(visible(fields, 'with_title', { style: 'notice' }), true)
  assert.equal(visible(fields, 'tint', {}), true)
  assert.equal(visible(fields, 'tint', { style: 'notice' }), false)
  assert.equal(visible(fields, 'words', {}), true)
  assert.equal(visible(fields, 'words', { quiet_ms: 0 }), false)
  assert.equal(visible(fields, 'nope', {}), false)
})

test('A field whose show-if field is hidden is hidden too', () => {
  assert.equal(visible(fields, 'deep', { style: 'notice', with_title: true }), true)
  // with_title is still true, but hidden: so is deep, as in Rust.
  assert.equal(visible(fields, 'deep', { style: 'chip', with_title: true }), false)
})

test('Numbers are kept in range and rounded the way Rust does', () => {
  const quiet = fields[4] as Extract<Field, { type: 'number' }>
  assert.deepEqual(fitNumber(quiet, 300), { kept: 300 })
  assert.deepEqual(fitNumber(quiet, 9000), { kept: 5000, note: '9000 is outside 0 to 5000, so 5000 is used' })
  assert.equal(fitNumber(quiet, 12.6).kept, 13)
})

test('Values, colours and apps', () => {
  assert.equal(valueOf(fields, 'style', {}), 'chip')
  assert.equal(valueOf(fields, 'style', { style: 'notice' }), 'notice')
  const tint = fields[6] as Extract<Field, { type: 'colour' }>
  assert.ok(colourFits(tint, '#2323233A') && colourFits(tint, '#a0b0c0'))
  assert.ok(!colourFits(tint, '#123') && !colourFits({ ...tint, alpha: false }, '#2323233A'))
  assert.ok(appFits('code.exe') && !appFits('C:\\code.exe') && !appFits('.exe') && !appFits('code'))
})

test("A mod's row says how it runs, and when Start again helps", () => {
  const mod = (over: Partial<ModInfo> = {}): ModInfo => ({
    id: 'made-up', on: true, granted: ['island'], stored: {}, problems: [], compatible: null,
    permissions: [{ name: 'island', words: 'Show notices', strong: false, granted: true }],
    manifest: { id: 'made-up', name: 'Made up', version: '1.0.0', author: 'Someone', description: '', nightsky: '>=1.0', api: 1, permissions: ['island'], memory_mb: 16, homepage: '', settings: [] },
    ...over,
  })
  const now = (over: Partial<ModStatus>): ModStatus => ({ id: 'made-up', state: 'running', error: null, errors: 0, ...over })
  assert.deepEqual(statusLine(mod(), now({}), true), { text: 'Running', bad: false, stopped: false })
  assert.deepEqual(statusLine(mod({ on: false }), null, true), { text: 'Off', bad: false, stopped: false })
  assert.equal(statusLine(mod(), null, false).text, "On · Project Night Sky isn't running")
  assert.equal(statusLine(mod(), null, true).text, 'On · starting')
  assert.deepEqual(statusLine(mod(), now({ state: 'stopped', error: 'made-up/main.luau:3: boom\nstack' }), true), { text: 'Stopped: made-up/main.luau:3: boom', bad: true, stopped: true })
  assert.equal(statusLine(mod(), now({ state: 'failed', error: 'no handler' }), true).stopped, true)
  assert.match(statusLine(mod(), now({ state: 'busy' }), true).text, /^Paused for a moment/)
  assert.deepEqual(statusLine(mod(), now({ errors: 2, error: 'oops' }), true), { text: 'Running · 2 errors, the last: oops', bad: true, stopped: false })
  const wants = mod({ permissions: [{ name: 'programs', words: 'Open programs', strong: true, granted: false }] })
  assert.equal(statusLine(wants, now({}), true).text, 'Running · not allowed: Open programs')
  assert.match(statusLine(mod({ problems: ['mod.toml: bad', 'two'] }), null, true).text, /^Can't be read: mod.toml: bad \(and 1 more\)/)
  assert.match(statusLine(mod({ compatible: 'needs Project Night Sky 9' }), null, true).text, /^Can't run: needs Project Night Sky 9/)
})
