import test from 'node:test'
import assert from 'node:assert/strict'
import { clampStudyProgress, extractStudyProgress } from './studyProgress.js'

test('extractStudyProgress parses marker, strips it and clamps progress', () => {
  const parsed = extractStudyProgress('讲清楚了。\n\n<!--notable-progress: 42 -->', 10)
  assert.equal(parsed.content, '讲清楚了。')
  assert.equal(parsed.progress, 42)
  assert.equal(extractStudyProgress('内容\n<!-- notable-progress：135 -->', 5).progress, 100)
  assert.equal(extractStudyProgress('内容\n<!--notable-progress:-3-->', 5).progress, 0)
})

test('extractStudyProgress falls back to previous progress when marker is missing', () => {
  const parsed = extractStudyProgress('没有进度标记的回复', 35)
  assert.equal(parsed.content, '没有进度标记的回复')
  assert.equal(parsed.progress, 35)
  assert.equal(clampStudyProgress('abc'), 0)
  assert.equal(extractStudyProgress('第一次\n<!--notable-progress:20-->\n<!--notable-progress:25-->', 0).progress, 25)
})

test('extractStudyProgress supports visible progress line markers', () => {
  const visible = extractStudyProgress('讲清楚了。\n【学习进度】45', 10)
  assert.equal(visible.content, '讲清楚了。')
  assert.equal(visible.progress, 45)
  const plain = extractStudyProgress('继续。\n学习进度：60%', 10)
  assert.equal(plain.content, '继续。')
  assert.equal(plain.progress, 60)
})
