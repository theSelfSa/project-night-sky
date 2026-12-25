import assert from 'node:assert/strict'
import { test } from 'node:test'
import { backStep, nextAt } from '../src/dialnav.ts'

test('turning goes to the next thing and round the ends', () => {
  assert.equal(nextAt(-1, true, 5), 0, 'nothing chosen yet: the first')
  assert.equal(nextAt(-1, false, 5), 4)
  assert.equal(nextAt(1, true, 5), 2)
  assert.equal(nextAt(4, true, 5), 0)
  assert.equal(nextAt(0, false, 5), 4)
  assert.equal(nextAt(0, true, 1), 0)
})

test('the top middle key goes back one step at a time', () => {
  const at = (over: Partial<Parameters<typeof backStep>[0]>) => backStep({ locked: false, sheet: false, inside: false, inPage: false, ...over })
  assert.equal(at({ locked: true, sheet: true, inside: true, inPage: true }), 'unlock', 'a slider first')
  assert.equal(at({ sheet: true, inside: true, inPage: true }), 'close', 'then what is open over the page')
  assert.equal(at({ inside: true, inPage: true }), 'up', 'then the page this one is inside')
  assert.equal(at({ inside: true }), 'up', 'from the rail too')
  assert.equal(at({ inPage: true }), 'rail')
  assert.equal(at({}), null, 'on the rail there is nothing to go back from')
})
