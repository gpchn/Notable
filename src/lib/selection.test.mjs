import test from 'node:test'
import assert from 'node:assert/strict'
import { topLevelIds } from './selection.js'

const flat = [
  { id: 1, parent_id: null },
  { id: 2, parent_id: 1 },
  { id: 3, parent_id: 2 },
  { id: 4, parent_id: 3 },
  { id: 5, parent_id: null },
  { id: 6, parent_id: 5 }
]

test('drops descendants when an ancestor is selected', () => {
  assert.deepEqual(topLevelIds(flat, [1, 2, 3, 4]), [1])
  assert.deepEqual(topLevelIds(flat, [2, 3, 4]), [2])
  assert.deepEqual(topLevelIds(flat, [1, 4]), [1])
})

test('keeps unrelated roots and children of unselected parents', () => {
  assert.deepEqual(topLevelIds(flat, [1, 6]), [1, 6])
  assert.deepEqual(topLevelIds(flat, [3, 5]), [3, 5])
})

test('preserves input order and treats missing parents/ids as roots', () => {
  assert.deepEqual(topLevelIds(flat, [3, 6]), [3, 6])
  assert.deepEqual(topLevelIds(flat, [6, 3]), [6, 3])
  assert.deepEqual(topLevelIds(flat, [3, 1]), [1])
  assert.deepEqual(topLevelIds(flat, [1, 3]), [1])
  assert.deepEqual(topLevelIds(flat, [99]), [99])
  assert.deepEqual(topLevelIds(flat, [99, 100]), [99, 100])
})

test('handles empty selection', () => {
  assert.deepEqual(topLevelIds(flat, []), [])
})

test('topLevelIds does not hang on cyclic parent data', () => {
  const flat = [
    { id: 1, parent_id: 2 },
    { id: 2, parent_id: 1 },
    { id: 3, parent_id: 3 }
  ]
  assert.deepEqual(topLevelIds(flat, [1]), [1])
  assert.deepEqual(topLevelIds(flat, [3]), [3])
  assert.deepEqual(topLevelIds(flat, [1, 2, 3]), [3])
})
