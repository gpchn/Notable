import test from 'node:test'
import assert from 'node:assert/strict'
import { extractTerms } from './terms.js'
import { matchSnippet } from './snippet.js'

test('keeps short Chinese and code terms', () => {
  assert.ok(extractTerms('还原').includes('还原'))
  assert.ok(extractTerms('C++').includes('c++'))
  assert.ok(extractTerms('在线').includes('在线'))
})

test('long questions keep a term from the middle', () => {
  const tokens = Array.from({ length: 60 }, (_, i) => (i === 30 ? '中段关键词' : `词${i}号`))
  const terms = extractTerms(tokens.join(' '))
  assert.ok(terms.length <= 40)
  assert.ok(terms.length > 0)
  const marker = ['中段', '段关', '关键', '键词', '中段关', '段关键', '关键词']
  assert.ok(terms.some((t) => marker.includes(t)))
})

test('snippet centers a deep match', () => {
  const text = '前置'.repeat(300) + '关键结论' + '后置'.repeat(300)
  assert.ok(matchSnippet(text, ['关键结论'], 1800).includes('关键结论'))
})
