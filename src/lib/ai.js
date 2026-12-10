import * as api from './api'

const STOP = new Set([
  '的', '了', '是', '在', '和', '与', '及', '或', '我', '你', '他', '她', '它',
  '我们', '你们', '他们', '什么', '怎么', '为什么', '如何', '哪', '哪个', '哪些',
  '这个', '那个', '这些', '那些', '关于', '一下', '帮我', '请', '找', '查', '看看',
  '笔记', '里', '有没有', '是否', '吗', '呢', '啊', '呀', '就', '也', '都', '还',
  '又', '很', '太', '一个', '一篇', '记得', '上次', '之前', '写过', '写了', '内容'
])

const LEAD = /^[的了是我你他她在和与及或吗呢啊呀就也都还又很太]+|[的了是我你他她在和与及或吗呢啊呀就也都还又很太]+$/g

// 中文没有空格，用 2~3 字滑窗造检索词；过滤停用词，按长度加权计分。
export function extractTerms(q) {
  const cleaned = (q || '').toLowerCase().replace(/[^\p{L}\p{N}]+/gu, ' ').trim()
  const terms = new Set()
  const add = (t) => {
    t = t.replace(LEAD, '')
    if (t.length >= 2 && !STOP.has(t)) terms.add(t)
  }
  for (const tok of cleaned.split(/\s+/).filter(Boolean)) {
    const cjk = /[\u4e00-\u9fff]/.test(tok)
    // 中文整句不加整串，只取滑窗；英文单词整体保留
    if (!cjk || tok.length <= 8) add(tok)
    if (cjk) {
      for (let i = 0; i <= tok.length - 2; i++) add(tok.slice(i, i + 2))
      for (let i = 0; i <= tok.length - 3; i++) add(tok.slice(i, i + 3))
    }
  }
  return [...terms].slice(0, 20)
}

export async function retrieve(q) {
  const terms = extractTerms(q)
  if (!terms.length) return []
  const lists = await Promise.all(terms.map((t) => api.searchNotes(t).catch(() => [])))
  const map = new Map()
  lists.forEach((hits, idx) => {
    const weight = Math.max(1, terms[idx].length)
    for (const h of hits) {
      const e = map.get(h.id) || { ...h, score: 0 }
      e.score += weight
      map.set(h.id, e)
    }
  })
  return [...map.values()]
    .sort((a, b) => b.score - a.score || b.updated_at - a.updated_at)
    .slice(0, 6)
}

export const SYSTEM_PROMPT =
  '你是 Notable 笔记助手。你只能依据用户提供的笔记片段回答，绝不使用片段以外的知识，绝不编造。' +
  '如果片段中没有答案，直接回答：「你的笔记里没有写到这个。」' +
  '用中文、简洁回答，必要时分点，不要复述原文。'
