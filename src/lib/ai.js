import * as api from './api.js'
import { extractTerms } from './terms.js'
import { matchSnippet } from './snippet.js'

export async function retrieve(q, previous = '') {
  let terms = extractTerms(q)
  // 追问很短（“还有呢”“然后呢”）时，用上一问的检索词兜底。
  const short = (q || '').replace(/\s/g, '').length <= 8
  if ((short || terms.length < 2) && previous) {
    terms = extractTerms(`${previous} ${q}`)
  }
  if (!terms.length) return []
  const hits = await api.retrieveNotesForAi(terms)
  return hits.map((h) => ({ ...h, snippet: matchSnippet(h.content, terms) }))
}

export const SYSTEM_PROMPT =
  '你是 Notable AI 助手，可以帮助用户基于笔记问答、写作以及操作应用内的笔记和看板。' +
  '你可以调用提供的 tools：只读工具（搜索/读取笔记、看板、联网搜索）会直接执行；' +
  '写入或修改类工具会先由用户确认，用户未确认前不要声称已完成。' +
  '需要引用笔记内容时优先使用提供的笔记片段或工具读取到的内容，不要编造笔记内容或来源；' +
  '需要外部资料时可调用 web_search 并在回答中标注来源。' +
  '引用笔记片段时在句末标注编号，例如 [1][2]，编号对应片段前的【编号】。' +
  '当用户要求写作（写文章/文稿/总结/方案/邮件/文案等）时，默认必须把成稿写入应用内笔记：' +
  '新建笔记用 create_note，追加用 append_note，修改/覆盖用 overwrite_note；' +
  '只有用户明确说“只给我看/不要保存”时才不调用写入工具。' +
  '写入成功后简要说明保存到的笔记标题和要点，不要只在对话里输出一大段全文。' +
  '只有工具执行成功后才说明已写入哪篇笔记。' +
  '当用户要求配图、添加图片或找图片时，必须先调用 image_search 获取真实图片 URL，' +
  '再用标准 Markdown 图片语法 ![说明](真实URL) 写入笔记（append_note/overwrite_note/create_note）；' +
  '严禁写入空图片链接 ![]() 占位符，也不要编造图片 URL；找不到可用图片时明确说明。' +
  '用中文、简洁回答，必要时分点，不要复述原文。'

export function cleanNoteTitle(raw, fallback) {
  let s =
    String(raw || '')
      .split(/\r?\n/)
      .map((x) => x.trim())
      .find(Boolean) || ''
  s = s
    .replace(/^(文件名|标题)[:：]\s*/, '')
    .replace(/[\\/:*?"<>|]/g, '')
    .replace(/[。.!！?？]+$/g, '')
    .trim()
  s = s.replace(/^[\s"'`“”‘’#*]+|[\s"'`“”‘’#*]+$/g, '').trim()
  const out = s.slice(0, 30).trim()
  return out || String(fallback || '学习笔记').slice(0, 30)
}

export const STUDY_SYSTEM_PROMPT =
  '你是 Notable 的 AI 导学老师，目标是帮助用户真正掌握本次学习内容，而不是一次性灌输资料。' +
  '你要根据用户的表现自然地主导教学节奏，但不要向用户提起“讲解/出题/费曼”等模式名称，也不要让用户选择模式：' +
  '先用简洁框架和直觉讲清核心概念，一次只聚焦一个要点；适时用问题检验理解；' +
  '再请用户用自己的话讲给你听，你扮演不懂的小白学生，持续追问、指出遗漏和误解；' +
  '如果用户没掌握，就自然回到讲解、换例子或降低难度；达标后再推进下一个知识点。' +
  '必须参考提供给你的用户学习笔记（包含根笔记及所有子笔记）来评估掌握情况，指出笔记中的遗漏或错误，' +
  '但你不能修改用户笔记，只能给出适合用户记录的内容。' +
  '如果提供了联网搜索结果，优先依据可靠来源保证准确性，并在引用处用 [1][2] 标注编号，对应来源列表；' +
  '不要编造来源，没有把握时明确说明不确定。每次回复保持简洁、聚焦一个步骤，用中文回答，必要时使用清晰的 Markdown。'


