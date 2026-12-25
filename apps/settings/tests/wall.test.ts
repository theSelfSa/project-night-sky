// The wallpaper preview plays the daemon's shaders as the daemon does: run with `npm test`.
import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import { test } from 'node:test'
import { SUBJECTS, UNIFORM_FLOATS, builtOf, ease, originOf, transitionName, uniforms } from '../src/wallgl.ts'
import { WALL_TRANSITIONS } from '../src/model.ts'
import { PICKER_STYLES, shuffled, toggled } from '../src/pickers.ts'

const shaders = JSON.parse(readFileSync(new URL('../src/wall-shaders.json', import.meta.url), 'utf8')) as Record<string, string>

test('Easing keeps the ends exact, as every shader needs', () => {
  assert.equal(ease(0), 0)
  assert.equal(ease(1), 1)
  assert.equal(ease(2), 1)
  assert.equal(ease(-1), 0)
  assert.ok(Math.abs(ease(0.5) - 0.5) < 1e-9)
  for (let t = 0; t < 1; t += 0.05) assert.ok(ease(t + 0.05) >= ease(t), `${t}`)
})

test('The uniforms fill the block the prelude lays out', () => {
  const u = uniforms(0.25, 640, 400, 0.5, 1.5, [0.2, 0.8])
  assert.equal(u.length, UNIFORM_FLOATS)
  assert.deepEqual([...u.slice(0, 4)].map((v) => Math.round(v * 100) / 100), [0.25, 1.6, 0.5, 1.5])
  assert.deepEqual([...u.slice(24, 26)], [640, 400], 'canvas size')
  assert.deepEqual([...u.slice(28, 30)].map((v) => Math.round(v * 10) / 10), [0.2, 0.8], 'origin')
  assert.deepEqual([...u.slice(44, 47)], [1, 1, 1], 'both pictures ours, fully opaque')
  assert.deepEqual([...u.slice(52, 60)], [0, 0, 0, 0, 0, 0, 0, 0], 'no masks, no subject')
  // Each shader declares the same fifteen vec4s, in this order.
  const block = shaders.fade.match(/struct Uniforms \{([^}]*)\}/)![1]
  assert.equal(block.match(/vec4 /g)!.length, UNIFORM_FLOATS / 4)
})

test("Masks and the new picture's subject go where the prelude reads them", () => {
  const u = uniforms(0.5, 640, 400, 0.5, 1, [0.5, 0.5], [true, true], SUBJECTS[1])
  assert.deepEqual([...u.slice(52, 54)], [1, 1], 'both pictures have masks')
  assert.deepEqual([...u.slice(56, 60)].map((v) => Math.round(v * 1000) / 1000), [0.3, 0.5, Math.round((0.17 / Math.SQRT2) * 1000) / 1000, 1], 'subject: centre, spread, present')
  // Without the new picture's mask its subject is not known.
  const v = uniforms(0.5, 640, 400, 0.5, 1, [0.5, 0.5], [true, false], SUBJECTS[1])
  assert.deepEqual([...v.slice(52, 60)], [1, 0, 0, 0, 0, 0, 0, 0])
})

test('The subject-aware transitions read the masks the player binds', () => {
  // Ink bleed waits on the new picture's subject, Dust keeps the old one's for last.
  assert.match(shaders['ink-bleed'], /uniform highp sampler2D _group_0_binding_5_fs;/)
  assert.match(shaders.dust, /uniform highp sampler2D _group_0_binding_4_fs;/)
})

test('Every built transition is a known one, with the samplers the player binds', () => {
  const built = builtOf(shaders)
  assert.ok(built.length >= 27)
  assert.ok(!built.includes(''))
  for (const id of built) {
    assert.ok(WALL_TRANSITIONS.includes(id), id)
    assert.match(shaders[id], /uniform highp sampler2D _group_0_binding_2_fs;/, id)
    assert.match(shaders[id], /uniform highp sampler2D _group_0_binding_3_fs;/, id)
    assert.match(shaders[id], /uniform Uniforms_block_0Fragment/, id)
  }
  assert.match(shaders[''], /gl_VertexID/)
})

test('Where a transition starts', () => {
  assert.deepEqual(originOf('auto', [0.1, 0.1]), [0.5, 0.5])
  assert.deepEqual(originOf('pointer', [0.1, 0.9]), [0.1, 0.9])
  assert.deepEqual(originOf('pointer', null), [0.5, 0.5])
  assert.deepEqual(originOf('dock', null), [0.5, 1])
})

test('Transitions read as words', () => {
  assert.equal(transitionName('soft-wipe'), 'Soft wipe')
  assert.equal(transitionName('crt'), 'Crt')
  assert.equal(transitionName('speed-lines'), 'Anime speed-lines')
  assert.equal(transitionName('freeze'), 'Freeze')
})

test('The transition list names every effect once, by family, each with a length of its own', async () => {
  const { FAMILIES, STUDIO_MS, NIGHTSKY, PLAIN_FADE, effectName, familyOf, ownLength } = await import('../src/paperfx.ts')
  const all = FAMILIES.flatMap((f) => f.ids)
  assert.equal(new Set(all).size, all.length, 'none twice')
  assert.deepEqual(FAMILIES.map((f) => f.name), ['Fade', 'Wipe', 'Warp', 'Break', 'Sand', 'Studio'])
  assert.equal(all.length, 30 + 9 + 5, 'the 30 effects, the 9 sand styles and the 5 Studio ones')
  assert.deepEqual(['fade', 'iris', 'sand-helix', 'paper-heart'].map(ownLength), [700, 1100, 2200, 3900])
  assert.deepEqual(Object.keys(STUDIO_MS).sort(), FAMILIES.find((f) => f.name === 'Studio')!.ids.slice().sort())
  assert.ok(!all.includes(PLAIN_FADE))
  assert.equal(effectName(null), 'Random')
  assert.equal(effectName('zoom-blur-pull'), 'Zoom blur pull')
  assert.equal(effectName('fadecolor'), 'Fade through colour')
  assert.equal(effectName(`${NIGHTSKY}iris`, transitionName), transitionName('iris'))
  assert.equal(familyOf('sand-helix'), 'Sand')
  assert.equal(familyOf(`${NIGHTSKY}iris`), 'Project Night Sky')
  assert.equal(familyOf('random'), '')
})

test('a shuffle of picker styles keeps the ones ticked, never none', () => {
  const all = PICKER_STYLES.map((s) => s.value)
  assert.deepEqual(shuffled(null), all)
  assert.deepEqual(shuffled(['nonsense']), all)
  // Older names count as what they became, once, in the order shown.
  assert.deepEqual(shuffled(['orbit', 'drum', 'coverflow']), ['coverflow', 'orbit'])
  assert.deepEqual(toggled(null, 'fan'), all.filter((v) => v !== 'fan'))
  assert.deepEqual(toggled(['orbit'], 'fan'), ['fan', 'orbit'])
  assert.deepEqual(toggled(['orbit'], 'orbit'), ['orbit'], 'the last one stays')
  assert.equal(toggled(all.filter((v) => v !== 'fan'), 'fan'), null, 'all of them is kept as none')
})
