import test from 'node:test'
import assert from 'node:assert/strict'
import {
  setFlusher,
  clearFlusher,
  hasPendingChanges,
  flushPending,
  discardPending
} from './saveBridge.js'

test('saveBridge: no flusher defaults', async () => {
  assert.equal(hasPendingChanges(), false)
  assert.equal(await flushPending(), true)
  assert.doesNotThrow(() => discardPending())
})

test('saveBridge: delegates pending, flush and discard to registered flusher', async () => {
  let pending = true
  let discarded = 0
  let result = true
  const flusher = async () => result
  setFlusher(
    flusher,
    () => pending,
    () => {
      discarded++
    }
  )
  assert.equal(hasPendingChanges(), true)
  assert.equal(await flushPending(), true)
  result = false
  assert.equal(await flushPending(), false)
  discardPending()
  assert.equal(discarded, 1)
})

test('saveBridge: clearFlusher only clears the matching flusher', async () => {
  const first = async () => false
  const second = async () => true
  setFlusher(
    first,
    () => true,
    () => {}
  )
  clearFlusher(second)
  assert.equal(hasPendingChanges(), true)
  assert.equal(await flushPending(), false)
  clearFlusher(first)
  assert.equal(hasPendingChanges(), false)
  assert.equal(await flushPending(), true)
})
