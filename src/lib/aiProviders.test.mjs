import test from 'node:test'
import assert from 'node:assert/strict'
import { AI_PROVIDERS, findProvider, providerRequiresKey } from './aiProviders.js'

test('AI provider presets are unique and complete', () => {
  const ids = AI_PROVIDERS.map((p) => p.id)
  assert.equal(new Set(ids).size, ids.length)
  assert.ok(AI_PROVIDERS.length >= 10)
  assert.equal(ids[0], 'notable')
  assert.equal(AI_PROVIDERS[0].name, 'Notable AI')
  assert.ok(ids.includes('notable'))
  assert.ok(ids.includes('deepseek'))
  assert.ok(ids.includes('anthropic'))
  assert.ok(ids.includes('gemini'))
  assert.ok(ids.includes('custom'))
  for (const provider of AI_PROVIDERS) {
    assert.ok(provider.name)
    if (provider.id !== 'custom') {
      assert.ok(provider.base.startsWith('http'))
      assert.ok(provider.model)
    }
  }
  assert.equal(findProvider('anthropic').id, 'anthropic')
  assert.equal(findProvider('unknown').id, 'custom')
  assert.equal(providerRequiresKey('ollama'), false)
  assert.equal(providerRequiresKey('anthropic'), true)
})
