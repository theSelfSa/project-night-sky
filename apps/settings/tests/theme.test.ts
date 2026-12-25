import assert from 'node:assert/strict'
import { test } from 'node:test'
import { lightness, readable } from '../src/theme.ts'

test('words on the theme\'s colour can be read', () => {
  assert.ok(lightness('#ffffff') > lightness('#808080') && lightness('#808080') > lightness('#000000'))
  const [dark, light] = ['#0A0B0C', '#F2F3F5']
  assert.equal(readable('#FFFFFF', [dark, light]), dark)
  assert.equal(readable('#5A0A12', [dark, light]), light)
})
