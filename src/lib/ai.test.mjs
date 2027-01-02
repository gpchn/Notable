import test from 'node:test'
import assert from 'node:assert/strict'
import { retrieve, SYSTEM_PROMPT, STUDY_SYSTEM_PROMPT, cleanNoteTitle } from './ai.js'
import {
  ASSISTANT_TOOLS,
  MUTATING_TOOLS,
  isWritingRequest,
  isImageRequest,
  hasInvalidImageMarkdown,
  parseToolArgs,
  previewText
} from './aiTools.js'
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
  assert.ok(SYSTEM_PROMPT.includes('tools'))
  assert.ok(SYSTEM_PROMPT.includes('[1][2]'))
  assert.ok(SYSTEM_PROMPT.includes('不要编造'))
  assert.ok(SYSTEM_PROMPT.includes('禁止大段文字'))
  assert.ok(STUDY_SYSTEM_PROMPT.includes('费曼'))
  assert.ok(STUDY_SYSTEM_PROMPT.includes('不能修改用户笔记'))
})

test('ai: study prompt enforces a calm socratic teaching cadence', () => {
  assert.ok(STUDY_SYSTEM_PROMPT.includes('禁止大段文字'))
  assert.ok(STUDY_SYSTEM_PROMPT.includes('【学习进度】数字'))
  assert.ok(STUDY_SYSTEM_PROMPT.trimEnd().endsWith('不能省略或沿用旧值。'))
  assert.ok(STUDY_SYSTEM_PROMPT.includes('提问是可选工具'))
  assert.ok(STUDY_SYSTEM_PROMPT.includes('每次最多 1 个问题'))
  assert.ok(STUDY_SYSTEM_PROMPT.includes('不能连续两轮只提问'))
  assert.ok(STUDY_SYSTEM_PROMPT.includes('不自问自答'))
  assert.ok(STUDY_SYSTEM_PROMPT.includes('最多围绕用户回答追问 1 次'))
  assert.ok(STUDY_SYSTEM_PROMPT.includes('不再追问这道题'))
  assert.ok(STUDY_SYSTEM_PROMPT.includes('阶段小结'))
  assert.ok(STUDY_SYSTEM_PROMPT.includes('直接讲/别问我/我先想想'))
  assert.ok(STUDY_SYSTEM_PROMPT.includes('主动判断学习是否结束'))
  assert.ok(STUDY_SYSTEM_PROMPT.includes('本次学习可以结束了'))
  assert.ok(STUDY_SYSTEM_PROMPT.includes('学会了/先到这里/想结束'))
})

test('ai: cleanNoteTitle sanitizes model output and falls back', () => {
  assert.equal(cleanNoteTitle('"Rust 所有权学习笔记"\n说明', '主题'), 'Rust 所有权学习笔记')
  assert.equal(cleanNoteTitle('文件名：借用检查？', '主题'), '借用检查')
  assert.equal(cleanNoteTitle('   ', '学习主题'), '学习主题')
  assert.equal(cleanNoteTitle('a/b:c', 'fallback'), 'abc')
})


test('aiTools: writing intent detection and argument parsing', () => {
  assert.equal(isWritingRequest('帮我写一篇纪念鲁迅先生的文章'), true)
  assert.equal(isWritingRequest('帮我写个周报'), true)
  assert.equal(isWritingRequest('润色一下这段话'), true)
  assert.equal(isWritingRequest('帮我翻译这段话'), true)
  assert.equal(isWritingRequest('只给我看，不要保存'), false)
  assert.equal(isWritingRequest('这个概念是什么意思'), false)
  assert.equal(isWritingRequest(''), false)
  assert.equal(isWritingRequest('总结是什么意思'), false)
  assert.equal(isWritingRequest('翻译是什么意思'), false)
  assert.equal(isImageRequest('添加一些配图'), true)
  assert.equal(isImageRequest('从网上找一些图片填入'), true)
  assert.equal(isImageRequest('不要配图了'), false)
  assert.equal(isImageRequest('什么是图像识别'), false)
  assert.equal(isImageRequest('解释一下图片内容'), false)
  assert.equal(hasInvalidImageMarkdown('![图]()'), true)
  assert.equal(hasInvalidImageMarkdown('![图](待填)'), true)
  assert.equal(hasInvalidImageMarkdown('![图](https://example.com/a.jpg)'), false)
  assert.deepEqual(parseToolArgs('{"a":1}'), { a: 1 })
  assert.equal(parseToolArgs('not json'), null)
  assert.equal(previewText('abcdef', 3), 'abc…')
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
  assert.equal(calls[0].cmd, 'retrieve_notes_for_ai')
  assert.deepEqual(calls[0].args.terms, extractTerms('项目复盘'))
  assert.equal(hits.length, 1)
  assert.equal(hits[0].id, 1)
  assert.equal(hits[0].title, '复盘')
  assert.ok(hits[0].snippet.includes('项目复盘'))
  assert.ok(hits[0].snippet.length <= 1800)
})

test('ai retrieve: pure follow-up uses previous question terms only', async () => {
  await retrieve('然后呢', '项目复盘')
  assert.equal(calls.length, 1)
  const terms = calls[0].args.terms
  assert.ok(terms.includes('项目复盘'))
  assert.ok(!terms.includes('然后'))
})

test('ai retrieve: unrelated short new question does not inherit previous question', async () => {
  await retrieve('帮我写个周报', '项目复盘')
  assert.equal(calls.length, 1)
  const terms = calls[0].args.terms
  assert.ok(terms.includes('周报'))
  assert.ok(!terms.includes('项目复盘'))
  assert.ok(!terms.includes('项目'))
})

test('ai retrieve: anaphora follow-up combines previous question and current terms', async () => {
  await retrieve('它有什么缺点', '项目复盘')
  assert.equal(calls.length, 1)
  const terms = calls[0].args.terms
  assert.ok(terms.includes('项目复盘'))
  assert.ok(terms.includes('缺点'))
})

test('ai retrieve: greeting does not search notes or inherit previous question', async () => {
  assert.deepEqual(await retrieve('你好', '项目复盘'), [])
  assert.equal(calls.length, 0)
})

test('ai retrieve: conversational short continuations reuse previous question', async () => {
  for (const reply of ['没懂', '还是不懂', '再详细一点', '再展开讲讲', '为什么呢']) {
    calls = []
    await retrieve(reply, '项目复盘')
    assert.equal(calls.length, 1, reply)
    assert.ok(calls[0].args.terms.includes('项目复盘'), reply)
  }
})

test('ai retrieve: long question with enough terms ignores previous question', async () => {
  const q = 'alpha beta'
  await retrieve(q, 'previousword')
  assert.equal(calls.length, 1)
  assert.deepEqual(calls[0].args.terms, extractTerms(q))
  assert.ok(!calls[0].args.terms.includes('previousword'))
})

test('ai retrieve: standalone single-term new question does not inherit previous question', async () => {
  await retrieve('zzzzzzzzzz', '旧问题')
  assert.equal(calls.length, 1)
  assert.deepEqual(calls[0].args.terms, ['zzzzzzzzzz'])
  assert.ok(!calls[0].args.terms.includes('旧问题'))
})

test('aiTools: tool registry has unique names and mutating tools are registered', () => {
  const names = ASSISTANT_TOOLS.map((t) => t.function.name)
  assert.equal(new Set(names).size, names.length)
  for (const name of MUTATING_TOOLS) assert.ok(names.includes(name), `${name} missing`)
  for (const tool of ASSISTANT_TOOLS) {
    assert.equal(tool.type, 'function')
    assert.ok(tool.function.description)
    assert.equal(tool.function.parameters.type, 'object')
    assert.equal(tool.function.parameters.additionalProperties, false)
  }
  assert.ok(MUTATING_TOOLS.has('delete_board'))
  assert.ok(!MUTATING_TOOLS.has('web_search'))
  for (const tool of ASSISTANT_TOOLS) {
    const needsConfirm = tool.function.description.includes('执行前需用户确认')
    assert.equal(
      MUTATING_TOOLS.has(tool.function.name),
      needsConfirm,
      `confirmation metadata mismatch for ${tool.function.name}`
    )
  }
})

test('aiTools: parseToolArgs and previewText edge cases', () => {
  assert.deepEqual(parseToolArgs(''), {})
  assert.deepEqual(parseToolArgs(null), {})
  assert.equal(parseToolArgs('[1,2]'), null)
  assert.equal(parseToolArgs('123'), null)
  assert.equal(parseToolArgs('"x"'), null)
  assert.equal(parseToolArgs('null'), null)
  assert.equal(previewText(null), '')
  assert.equal(previewText(undefined), '')
  assert.equal(previewText('abcdef', 6), 'abcdef')
  assert.equal(previewText(12345, 2), '12…')
})

test('aiTools: image and writing intent edge cases', () => {
  assert.equal(isImageRequest(null), false)
  assert.equal(isImageRequest('   '), false)
  assert.equal(isImageRequest('插入一张图'), true)
  assert.equal(isImageRequest('搜索图片'), true)
  assert.equal(isImageRequest('搜索图片，不用配图'), false)
  assert.equal(isImageRequest('别配图了'), false)
  assert.equal(isImageRequest('什么是插图'), true)

  assert.equal(isWritingRequest(null), false)
  assert.equal(isWritingRequest('写一段感谢信'), true)
  assert.equal(isWritingRequest('请起草一份合同'), true)
  assert.equal(isWritingRequest('总结成三点'), true)
  assert.equal(isWritingRequest('帮我改写一下'), true)
  assert.equal(isWritingRequest('把这段翻译成英文'), true)
  assert.equal(isWritingRequest('生成一份报告'), true)
  assert.equal(isWritingRequest('写代码'), false)
  assert.equal(isWritingRequest('先别保存，只输出就行'), false)
  assert.equal(isWritingRequest('写一篇文章，不要写入文件'), false)
})

test('aiTools: invalid image markdown detection', () => {
  assert.equal(hasInvalidImageMarkdown('![a](   )'), true)
  assert.equal(hasInvalidImageMarkdown('![a](待补充)'), true)
  assert.equal(hasInvalidImageMarkdown('![a](placeholder)'), true)
  assert.equal(hasInvalidImageMarkdown('![a](URL)'), true)
  assert.equal(hasInvalidImageMarkdown('![a](…)'), true)
  assert.equal(hasInvalidImageMarkdown('![a](https://x.test/a.png)'), false)
  assert.equal(hasInvalidImageMarkdown(''), false)
  assert.equal(hasInvalidImageMarkdown(null), false)
})
