import { test } from 'node:test'
import assert from 'node:assert/strict'
import { usedWords } from '../src/used.ts'

test('what was counted is said in words', () => {
  assert.deepEqual(usedWords('Work · Claude | turn: Volume'), { name: 'Volume', about: 'Work · Claude, by turning' })
  assert.deepEqual(usedWords('Browser | key: Play / pause'), { name: 'Play / pause', about: 'Browser, with a key' })
  // Those of no known kind stay as they were written.
  assert.deepEqual(usedWords('Browser | Tabs ended by window'), { name: 'Tabs ended by window', about: 'Browser' })
  assert.deepEqual(usedWords('volume right after Tabs ended'), { name: 'Volume right after Tabs ended', about: '' })
  assert.deepEqual(usedWords('Music | note: A'), { name: 'Note: A', about: 'Music' })
})
