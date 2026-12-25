import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import { test } from 'node:test'

const read = (path: string) => readFileSync(new URL(path, import.meta.url), 'utf8')

test('every part of a look can be picked from another theme', () => {
  const rust = read('../../../crates/nightsky-theme/src/look.rs')
  const { settings } = JSON.parse(read('../src/settings.json')) as { settings: { id: string }[] }
  const known = [...rust.slice(rust.indexOf('LAYERS'), rust.indexOf('];')).matchAll(/\("(\w+)", "([\w ]+)"\)/g)].map((m) => m[1])
  const offered = settings.map((s) => s.id).filter((id) => id.startsWith('appearance.layers.')).map((id) => id.split('.')[2])
  assert.equal(known.length, 7)
  assert.deepEqual(offered, known)
})

test('a look is tried for as long as Project Night Sky keeps it up', () => {
  const daemon = /TRY_FOR: Duration = Duration::from_secs\((\d+)\)/.exec(read('../../../crates/nightsky-daemon/src/vibe/mod.rs'))?.[1]
  const here = /TRY_S = (\d+)/.exec(read('../src/look.ts'))?.[1]
  assert.ok(daemon)
  assert.equal(here, daemon)
})
