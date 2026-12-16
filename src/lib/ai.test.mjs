import test from 'node:test'
import assert from 'node:assert/strict'
import { retrieve, SYSTEM_PROMPT } from './ai.js'
import { extractTerms } from './terms.js'

let calls = []
let respond = () => []

globalThis.window = {
  __TAURI_INTERNALS__: {
    invoke: async (cmd, args) => {
      calls.push({ cmd, args })
      return respond(cmd, args)
    }
  }
}

test.beforeEach(() => {
  calls = []
  respond = () => []
})

test('ai: prompt keeps citation and grounding rules', () => {
  assert.ok(SYSTEM_PROMPT.includes('Notable'))
  assert.ok(SYSTEM_PROMPT.includes('你的笔记里没有写到这个。'))
  assert.ok(SYSTEM_PROMPT.includes('[1][2]'))
})

test('ai retrieve: returns nothing for empty query without invoking backend', async () => {
  assert.deepEqual(await retrieve(''), [])
  assert.deepEqual(await retrieve(null), [])
  assert.equal(calls.length, 0)
})

test('ai retrieve: extracts terms, fetches hits and attaches centered snippet', async () => {
  const content = '前置'.repeat(300) + '项目复盘' + '后置'.repeat(300)
  respond = () => [{ id: 1, title: '复盘', content, updated_at: 10 }]
  const hits = await retrieve('项目复盘')
  assert.equal(calls.length, 1)
  assert.equal(calls[0].cmd, 'retrieve_notes')
  assert.deepEqual(calls[0].args.terms, extractTerms('项目复盘'))
  assert.equal(hits.length, 1)
  assert.equal(hits[0].id, 1)
  assert.equal(hits[0].title, '复盘')
  assert.ok(hits[0].snippet.includes('项目复盘'))
  assert.ok(hits[0].snippet.length <= 1800)
})

test('ai retrieve: short follow-up merges previous question', async () => {
  await retrieve('然后呢', '项目复盘')
  assert.equal(calls.length, 1)
  const terms = calls[0].args.terms
  assert.ok(terms.includes('项目复盘'))
  assert.ok(terms.includes('然后'))
})

test('ai retrieve: long question with enough terms ignores previous question', async () => {
  const q = 'alpha beta'
  await retrieve(q, 'previousword')
  assert.equal(calls.length, 1)
  assert.deepEqual(calls[0].args.terms, extractTerms(q))
  assert.ok(!calls[0].args.terms.includes('previousword'))
})

test('ai retrieve: long question with fewer than two terms still uses previous question', async () => {
  await retrieve('zzzzzzzzzz', '旧问题')
  assert.equal(calls.length, 1)
  assert.ok(calls[0].args.terms.includes('旧问题'))
  assert.ok(calls[0].args.terms.includes('zzzzzzzzzz'))
})
