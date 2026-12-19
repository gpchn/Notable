import test from 'node:test'
import assert from 'node:assert/strict'

globalThis.localStorage = {
  getItem: (k) => (k === 'notable.graphSettings' ? '{bad json' : null),
  setItem: () => {},
  removeItem: () => {},
  clear: () => {}
}
globalThis.window = {
  __TAURI_INTERNALS__: {
    invoke: async () => []
  }
}

test('store falls back to default graph settings when localStorage is corrupted', async () => {
  const { state } = await import('./store.js')
  assert.equal(state.graphShowParents, true)
  assert.equal(state.graphShowIsolated, true)
  assert.equal(state.graphAnimate, true)
})
