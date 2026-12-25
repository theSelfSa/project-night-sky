// Every button's request is one the backend takes. A page that asks for
// something refused only shows it when it's pressed. Run with `npm test`.
import assert from 'node:assert/strict'
import { readFileSync, readdirSync } from 'node:fs'
import { test } from 'node:test'

const read = (path: string) => readFileSync(new URL(path, import.meta.url), 'utf8')
const files = readdirSync(new URL('../src', import.meta.url), { recursive: true }).map((f) => String(f).replaceAll('\\', '/')).filter((f) => /\.tsx?$/.test(f) && f !== 'preview.ts')
const source = files.map((f) => read(`../src/${f}`)).join('\n')
const all = (text: string, re: RegExp) => [...new Set([...text.matchAll(re)].map((m) => m[1]))].sort()
/** The words matched at the start of a match's arms: `"a" | "b" if … =>`. */
const arms = (text: string) => new Set([...text.matchAll(/^\s*((?:"[\w]*"(?:\s*\|\s*)?)+)(?: if [^\n]*?)? =>/gm)].flatMap((m) => [...m[1].matchAll(/"(\w*)"/g)].map((w) => w[1])))
const between = (text: string, from: string, to: string) => {
  const at = text.indexOf(from)
  assert.ok(at >= 0, from)
  return text.slice(at, text.indexOf(to, at + from.length))
}

const lib = read('../src-tauri/src/lib.rs')
const daemon = (file: string) => read(`../../../crates/nightsky-daemon/src/${file}`)
const channel = daemon('app/channel.rs')

test('every command the window calls is there', () => {
  const there = new Set(between(lib, 'generate_handler![', ']').split(/[\s,]+/).map((c) => c.split('::').pop()!))
  const called = all(source, /invoke(?:<[^(]*>)?\('(\w+)'/g)
  assert.ok(called.length > 70, `${called.length} found`)
  assert.deepEqual(called.filter((c) => !there.has(c)), [])
})

test('every request may be sent, and the background app knows it', () => {
  const may = new Set(all(between(lib, 'const WINDOW_OPS', ';'.concat('\n')).split('= [')[1], /"(\w+)"/g))
  const knows = arms(channel)
  const sent = all(source, /\bop: '(\w+)'/g)
  assert.ok(sent.length > 12, `${sent.length} found`)
  assert.deepEqual(sent.filter((op) => !may.has(op)), [], 'refused by this window')
  assert.deepEqual(sent.filter((op) => !knows.has(op)), [], 'unknown to the background app')
  assert.deepEqual([...may].filter((op) => !knows.has(op)), [], 'allowed, but nothing answers')
  // The one thing it runs has a command of its own.
  assert.ok(!may.has('run') && !/op: ['"]run['"]/.test(source))
})

test('what a request says to do is known', () => {
  // One line of code each, so an op and its `do` are read together.
  const todo = (op: string) => all(source, new RegExp(`op: '${op}', do: '(\\w+)'`, 'g'))
  const part = (op: string) => arms(channel.slice(channel.indexOf(`            "${op}" =>`)).split(/\n {12}"/, 2).join('\n'))
  // Stop it, and turn it back on.
  assert.deepEqual(all(read('../src/parts/glass.tsx'), /\bgo\('(\w+)'/g).filter((what) => !part('glass').has(what)), [])
  for (const op of ['widgets', 'cutout', 'glass']) for (const what of todo(op)) assert.ok(part(op).has(what), `${op} ${what}`)
  // What's asked of the desk itself, and what's done to its widgets.
  const say = arms(daemon('desk/host/say.rs'))
  const desk = [...all(source, /\baskDesk\(\{ do: '(\w+)'/g)]
  assert.ok(desk.length > 10, `${desk.length} found`)
  assert.deepEqual(desk.filter((what) => !say.has(what) && !part('widgets').has(what)), [])
  const doing = between(read('../../../crates/nightsky-widgets/src/edit.rs'), 'pub enum Do {', '\n}')
  const can = new Set([...doing.matchAll(/^ {4}([A-Z]\w+)/gm)].map((m) => m[1].toLowerCase()))
  const done = [...all(source, /\b(?:act|actSaid|to)\(\{ do: '(\w+)'/g)]
  assert.ok(done.length > 15, `${done.length} found`)
  assert.deepEqual(done.filter((what) => !can.has(what)), [])
  const look = arms(daemon('app/vibe.rs'))
  for (const what of todo('look')) assert.ok(look.has(what), `look ${what}`)
  for (const what of all(source, /\bdesk\(\{ do: '(\w+)'/g)) assert.ok(channel.includes(`("${what}", `), `desktop ${what}`)
  for (const what of all(source, /api\.lock\(\{ do: '(\w+)'/g)) assert.ok(part('lock').has(what), `lock ${what}`)
  const walls = daemon('app/wall_sources.rs')
  const known = new Set([...arms(walls), ...all(between(walls, 'if let "everyday"', '='), /"(\w+)"/g)])
  const asked = all(source, /\b(?:wall|ask|api\.wallpaper)\(\{ do: '(\w+)'/g)
  assert.ok(asked.length > 15, `${asked.length} found`)
  assert.deepEqual(asked.filter((what) => !known.has(what)), [])
  // The picture that comes next and the picker have a command of their own.
  assert.deepEqual(all(source, /\bask\('(\w+)'\)/g), ['next', 'pick'])
})
