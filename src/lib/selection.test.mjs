import test from 'node:test'
import assert from 'node:assert/strict'
import { topLevelIds } from './selection.js'

const flat = [
  { id: 1, parent_id: null },
  { id: 2, parent_id: 1 },
  { id: 3, parent_id: 2 },
  { id: 4, parent_id: null },
  { id: 5, parent_id: 4 }
]

test('drops descendants when an ancestor is selected', () => {
  assert.deepEqual(topLevelIds(flat, [1, 2, 3]), [1])
  assert.deepEqual(topLevelIds(flat, [2, 3]), [2])
})

test('keeps unrelated roots and children of unselected parents', () => {
  assert.deepEqual(topLevelIds(flat, [1, 5]), [1, 5])
  assert.deepEqual(topLevelIds(flat, [3, 4]), [3, 4])
})

test('handles empty and missing ids', () => {
  assert.deepEqual(topLevelIds(flat, []), [])
  assert.deepEqual(topLevelIds(flat, [99]), [99])
})
