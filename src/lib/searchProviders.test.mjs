import test from 'node:test'
import assert from 'node:assert/strict'
import { SEARCH_PROVIDERS, findSearchProvider } from './searchProviders.js'

test('search providers expose unique ids and expected capabilities', () => {
  const ids = SEARCH_PROVIDERS.map((p) => p.id)
  assert.equal(new Set(ids).size, ids.length)
  assert.deepEqual(ids, ['bing', 'exa', 'tavily', 'brave', 'serper', 'searxng'])
  assert.equal(findSearchProvider('unknown').id, 'bing')
  assert.equal(findSearchProvider('searxng').needsUrl, true)
  assert.equal(findSearchProvider('searxng').requiresKey, false)
  assert.equal(findSearchProvider('tavily').requiresKey, true)
  assert.equal(findSearchProvider('bing').requiresKey, false)
})
