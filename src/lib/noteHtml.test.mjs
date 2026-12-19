import test from 'node:test'
import assert from 'node:assert/strict'
import { sanitizeNoteHtml } from './noteHtml.js'

test('sanitizeNoteHtml keeps safe embedded html and strips active content', () => {
  assert.equal(
    sanitizeNoteHtml('<div style="color:red">标题</div>'),
    '<div style="color:red">标题</div>'
  )
  assert.ok(!sanitizeNoteHtml('<img src=x onerror=alert(1)>').includes('onerror'))
  assert.ok(!sanitizeNoteHtml('<script>alert(1)</script>正文').includes('script'))
  assert.ok(!sanitizeNoteHtml('<style>body{display:none}</style>正文').includes('style'))
  assert.ok(!sanitizeNoteHtml('<iframe src="https://x"></iframe>正文').includes('iframe'))
  assert.ok(!sanitizeNoteHtml('<a href="javascript:alert(1)">链接</a>').includes('javascript:'))
  assert.ok(sanitizeNoteHtml('<details><summary>展开</summary>内容</details>').includes('<details>'))
})

test('sanitizeNoteHtml preserves code blocks and inline code', () => {
  const fenced = '```html\n<script>alert(1)</script>\n```'
  assert.equal(sanitizeNoteHtml(fenced), fenced)
  assert.equal(sanitizeNoteHtml('`<img onerror=x>`'), '`<img onerror=x>`')
})
