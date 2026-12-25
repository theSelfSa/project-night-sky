import assert from 'node:assert/strict'
import { test } from 'node:test'
import { inUse } from '../src/sets.ts'

test('the set in use is what Project Night Sky says, never a guess', () => {
  const sets = [{ name: 'Work' }, { name: 'Night' }]
  assert.equal(inUse('Night', sets), 'Night')
  assert.equal(inUse(undefined, sets), '', 'the first one may not be it')
  assert.equal(inUse(undefined, []), 'Everything', 'the only one there is')
  assert.equal(inUse('', [{ name: 'everything' }]), 'Everything')
})
