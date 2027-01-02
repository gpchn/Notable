import test from 'node:test'
import assert from 'node:assert/strict'
import { buildQuotedContent, formatQuoteBlock, parseQuotedContent } from './studyQuote.js'

test('buildQuotedContent formats quote block and question', () => {
  assert.equal(formatQuoteBlock('第一行\n\n第二行'), '> 第一行\n>\n> 第二行')
  assert.equal(buildQuotedContent('这里没懂', '第一行\n第二行'), '> 第一行\n> 第二行\n\n这里没懂')
  assert.equal(buildQuotedContent('  ', '引用内容'), '> 引用内容\n\n请解释这段内容。')
  assert.equal(buildQuotedContent('普通问题', ''), '普通问题')
})

test('parseQuotedContent separates quote and body and ignores plain blockquote', () => {
  assert.deepEqual(parseQuotedContent('> 第一行\n>\n> 第二行\n\n这里没懂'), {
    quote: '第一行\n\n第二行',
    body: '这里没懂'
  })
  assert.deepEqual(parseQuotedContent('> 只有引用'), { quote: '只有引用', body: '' })
  assert.deepEqual(parseQuotedContent('> 没有空行\n普通内容'), {
    quote: '',
    body: '> 没有空行\n普通内容'
  })
  assert.deepEqual(parseQuotedContent('普通问题'), { quote: '', body: '普通问题' })
})
