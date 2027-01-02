import test from 'node:test'
import assert from 'node:assert/strict'
import { clampStudyProgress, extractStudyProgress, findStudyProgress } from './studyProgress.js'

test('extractStudyProgress parses only 【学习进度】N format', () => {
  const parsed = extractStudyProgress('讲清楚了。\n【学习进度】42', 10)
  assert.equal(parsed.content, '讲清楚了。')
  assert.equal(parsed.progress, 42)
  assert.equal(extractStudyProgress('内容\n【学习进度】135', 5).progress, 100)
  assert.equal(extractStudyProgress('内容\n【学习进度】-3', 5).progress, 0)
  assert.equal(extractStudyProgress('最后\n【学习进度】20\n【学习进度】25', 0).progress, 25)
})

test('extractStudyProgress falls back to previous progress for old or missing formats', () => {
  const missing = extractStudyProgress('没有进度标记的回复', 35)
  assert.equal(missing.content, '没有进度标记的回复')
  assert.equal(missing.progress, 35)
  assert.equal(extractStudyProgress('旧格式\n<!--notable-progress: 80 -->', 35).progress, 35)
  assert.equal(extractStudyProgress('旧格式\n学习进度：60%', 35).progress, 35)
  assert.equal(clampStudyProgress('abc'), 0)
  assert.equal(findStudyProgress('没有进度'), null)
  assert.equal(findStudyProgress('...\n【学习进度】42'), 42)
})
