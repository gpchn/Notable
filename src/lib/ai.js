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
  const hits = await api.retrieveNotes(terms)
  return hits.map((h) => ({ ...h, snippet: matchSnippet(h.content, terms) }))
}

export const SYSTEM_PROMPT =
  '你是 Notable 笔记助手。你只能依据用户提供的笔记片段回答，绝不使用片段以外的知识，绝不编造。' +
  '如果片段中没有答案，直接回答：「你的笔记里没有写到这个。」' +
  '引用片段时在句末标注编号，例如 [1][2]，编号对应片段前的【编号】。' +
  '用中文、简洁回答，必要时分点，不要复述原文。'
