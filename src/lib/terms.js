const STOP = new Set([
  '的', '了', '是', '在', '和', '与', '及', '或', '我', '你', '他', '她', '它',
  '我们', '你们', '他们', '什么', '怎么', '为什么', '如何', '哪', '哪个', '哪些',
  '这个', '那个', '这些', '那些', '关于', '一下', '帮我', '请', '找', '查', '看看',
  '笔记', '里', '有没有', '是否', '吗', '呢', '啊', '呀', '就', '也', '都', '还',
  '又', '很', '太', '一个', '一篇', '记得', '上次', '之前', '写过', '写了', '内容',
  '请问', '麻烦', '帮忙', '一些', '一点', '这样', '那样', '这种', '那种',
  '总结', '概括', '归纳', '解释', '介绍', '说明', '分析', '梳理', '整理', '展开',
  '详细', '具体', '举例', '例子', '说说', '讲讲', '聊聊', '生成', '写出', '写个',
  '写一篇', '写一段', '继续', '然后', '接着', '还有', '接下来', '下一步', '再来',
  '往下', '后面', '上面', '前面', '你好', '您好', '谢谢', '感谢', '好的', '好吧',
  '可以', '行', '嗯', '哦', '知道了', '明白', '明白了', '没问题', '东西', '事情',
  '时候', '地方', '方式', '部分', '情况', '方面', '现在', '今天', '最近', '刚才',
  '因为', '所以', '但是', '而且', '如果', '虽然', '或者', '以及', '对于', '通过',
  '进行', '需要', '应该', '能够', '已经', '还是', '就是', '不是', '没有', '多少'
])

const MAX_TERMS = 40
const EDGE_STOP = new Set('的了是在和与及或我你他她它吗呢啊呀吧就也都很太请帮找查看看'.split(''))
const PARTICLE = new Set('的了是在和与及或吗呢啊呀吧就也都很太我你他她它'.split(''))

function cleanToken(tok) {
  let start = 0
  let end = tok.length
  while (start < end && EDGE_STOP.has(tok[start])) start++
  while (end > start && EDGE_STOP.has(tok[end - 1])) end--
  if (start === end) return ''
  const stripped = tok.slice(start, end)
  // 保留“了解/在线/目的”这类以虚词字符开头或结尾的实词。
  return stripped.length >= 2 ? stripped : tok
}

function allParticles(t) {
  for (const ch of t) if (!PARTICLE.has(ch)) return false
  return true
}

// 中文没有空格，用 2~3 字滑窗造检索词；停用词按完整词过滤。
export function extractTerms(q) {
  const cleaned = (q || '').toLowerCase().replace(/[^\p{L}\p{N}+#]+/gu, ' ').trim()
  const terms = new Set()
  const add = (t) => {
    if (t.length < 2 || STOP.has(t) || allParticles(t)) return
    terms.add(t)
  }
  for (const rawTok of cleaned.split(/\s+/).filter(Boolean)) {
    // 中英文混写没有空格时按字符类型拆开，避免丢掉 Rust/SQL 这类关键词。
    for (const part of rawTok.match(/[\u4e00-\u9fff]+|[^\u4e00-\u9fff]+/gu) || []) {
      if (!/^[\u4e00-\u9fff]/.test(part)) {
        add(part)
        continue
      }
      const tok = cleanToken(part)
      if (!tok) continue
      if (tok.length <= 4) add(tok)
      for (let i = 0; i <= tok.length - 2; i++) add(tok.slice(i, i + 2))
      for (let i = 0; i <= tok.length - 3; i++) add(tok.slice(i, i + 3))
    }
  }
  const all = [...terms]
  if (all.length <= MAX_TERMS) return all
  // 均匀取样，避免长问题的中间部分被整段丢掉。
  const step = all.length / MAX_TERMS
  const picked = []
  for (let i = 0; i < MAX_TERMS; i++) picked.push(all[Math.floor(i * step)])
  return [...new Set(picked)]
}
