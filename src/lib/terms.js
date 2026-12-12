const STOP = new Set([
  '的', '了', '是', '在', '和', '与', '及', '或', '我', '你', '他', '她', '它',
  '我们', '你们', '他们', '什么', '怎么', '为什么', '如何', '哪', '哪个', '哪些',
  '这个', '那个', '这些', '那些', '关于', '一下', '帮我', '请', '找', '查', '看看',
  '笔记', '里', '有没有', '是否', '吗', '呢', '啊', '呀', '就', '也', '都', '还',
  '又', '很', '太', '一个', '一篇', '记得', '上次', '之前', '写过', '写了', '内容'
])

const MAX_TERMS = 40

// 中文没有空格，用 2~3 字滑窗造检索词；停用词按完整词过滤。
export function extractTerms(q) {
  const cleaned = (q || '').toLowerCase().replace(/[^\p{L}\p{N}+#]+/gu, ' ').trim()
  const terms = new Set()
  const add = (t) => {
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
  const all = [...terms]
  if (!all.length) {
    const raw = (q || '').trim().toLowerCase()
    if (raw) return [raw]
  }
  if (all.length <= MAX_TERMS) return all
  // 均匀取样，避免长问题的中间部分被整段丢掉。
  const step = all.length / MAX_TERMS
  const picked = []
  for (let i = 0; i < MAX_TERMS; i++) picked.push(all[Math.floor(i * step)])
  return [...new Set(picked)]
}
