import test from 'node:test'
import assert from 'node:assert/strict'
import { extractTerms } from './terms.js'
import { matchSnippet } from './snippet.js'

test('extractTerms: keeps Chinese bigrams/trigrams, code terms and case-insensitive words', () => {
  const terms = extractTerms('项目复盘')
  for (const t of ['项目复盘', '项目', '目复', '复盘', '项目复', '目复盘']) {
    assert.ok(terms.includes(t), `missing ${t}`)
  }
  assert.ok(extractTerms('C++').includes('c++'))
  assert.ok(extractTerms('SQLite').includes('sqlite'))
  const mixed = extractTerms('AI 助手')
  assert.ok(mixed.includes('ai'))
  assert.ok(mixed.includes('助手'))
})

test('extractTerms: strips punctuation between tokens and skips long raw Chinese sentences', () => {
  const terms = extractTerms('项目,复盘!')
  assert.ok(terms.includes('项目'))
  assert.ok(terms.includes('复盘'))
  assert.ok(!terms.includes('项目复盘'), 'tokens separated by punctuation should not be joined')
  const long = extractTerms('一二三四五六七八九十')
  assert.ok(!long.includes('一二三四五六七八九十'))
  assert.ok(long.includes('一二'))
  assert.ok(long.includes('一二三'))
})

test('extractTerms: empty input and single-character fallback', () => {
  assert.deepEqual(extractTerms(''), [])
  assert.deepEqual(extractTerms(null), [])
  assert.deepEqual(extractTerms('的'), ['的'])
  assert.deepEqual(extractTerms('??'), ['??'])
})

test('extractTerms: long questions keep a term from the middle and cap at 40 unique terms', () => {
  const tokens = Array.from({ length: 60 }, (_, i) => (i === 30 ? '中间关键词' : `词${i}条`))
  const terms = extractTerms(tokens.join(' '))
  assert.ok(terms.length <= 40)
  assert.ok(terms.length > 0)
  assert.equal(new Set(terms).size, terms.length)
  const marker = ['中间', '间关', '关键', '键词', '中间关', '间关键', '关键词']
  assert.ok(terms.some((t) => marker.includes(t)))
})

test('matchSnippet: empty text and missing match behavior', () => {
  assert.equal(matchSnippet('', ['x']), '')
  assert.equal(matchSnippet(null, ['x']), '')
  assert.equal(matchSnippet('abcdef', ['zzz'], 4), 'abcd')
  assert.equal(matchSnippet('a'.repeat(2000), [], 1800).length, 1800)
  assert.equal(matchSnippet('a'.repeat(2000), []).length, 1800)
})

test('matchSnippet: centers deep match and clamps at start', () => {
  const text = '前置'.repeat(300) + '关键结论' + '后置'.repeat(300)
  const snippet = matchSnippet(text, ['关键结论'], 1800)
  assert.ok(snippet.includes('关键结论'))
  assert.ok(snippet.length <= 1800)
  const near = matchSnippet('关键结论' + '尾部'.repeat(20), ['关键结论'], 60)
  assert.ok(near.startsWith('关键结论'))
})

test('matchSnippet: prefers rarer term and longer term on ties', () => {
  const text = '常见'.repeat(20) + '填充'.repeat(80) + '稀有' + '尾部'.repeat(10)
  const rare = matchSnippet(text, ['常见', '稀有'], 40)
  assert.ok(rare.includes('稀有'))
  const tie = 'ab abc'
  const longer = matchSnippet(tie, ['ab', 'abc'], 4)
  assert.ok(longer.includes('abc'))
})

test('matchSnippet: case-insensitive matching', () => {
  const text = '012345Hello World!'
  const snippet = matchSnippet(text, ['WORLD'], 10)
  assert.ok(snippet.toLowerCase().includes('world'))
})

test('extractTerms: only stop words or punctuation falls back to raw query', () => {
  assert.deepEqual(extractTerms('的'), ['的'])
  assert.deepEqual(extractTerms('  ???  '), ['???'])
  assert.ok(extractTerms('的了吗').includes('的了吗'))
  assert.ok(extractTerms('项目 的 复盘').includes('项目'))
  assert.ok(!extractTerms('项目的复盘').includes('的'))
})

test('matchSnippet: ignores empty terms and keeps first match when counts tie', () => {
  const text = 'aa bb aa'
  const snippet = matchSnippet(text, ['', null, 'aa'], 20)
  assert.equal(snippet, text)
  assert.equal(matchSnippet('abc', null), 'abc')
  const tied = matchSnippet('x y', ['x', 'y'], 10)
  assert.equal(tied, 'x y')
  assert.equal(matchSnippet('0123456789', ['9'], 5), '89')
})

test('matchSnippet ignores null terms safely', () => {
  assert.equal(matchSnippet('abcdef', [null, '', 'cd'], 10), 'abcdef')
  assert.equal(matchSnippet('abcdef', [null], 3), 'abc')
})
