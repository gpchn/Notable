const DANGEROUS_BLOCK = /<(script|style|iframe|object|embed)\b[^>]*>[\s\S]*?<\/\1\s*>/gi

function sanitizeSegment(segment) {
  let s = segment
    .replace(DANGEROUS_BLOCK, '')
    .replace(/<(script|style|iframe|object|embed)\b[^>]*\/?>/gi, '')
    .replace(/<\/(script|style|iframe|object|embed)\s*>/gi, '')
  return s.replace(/<[^>]*>/g, (tag) => {
    if (/^<\//.test(tag)) return tag
    return tag
      .replace(/\s+on[a-z]+\s*=\s*(?:"[^"]*"|'[^']*'|[^\s>]+)/gi, '')
      .replace(
        /\b(href|src)\s*=\s*(?:"\s*javascript:[^"]*"|'\s*javascript:[^']*'|javascript:[^\s>]+)/gi,
        '$1="#"'
      )
  })
}

// 允许笔记内嵌常见 HTML（details/div/span/img/style 属性等），但去掉脚本、样式表、内嵌框架和事件属性。
export function sanitizeNoteHtml(md) {
  const text = String(md || '')
  const blocks = text.split(/(```[\s\S]*?```|~~~[\s\S]*?~~~)/g)
  return blocks
    .map((block, index) => {
      if (index % 2 === 1) return block
      const pieces = block.split(/(`+[^`]*`+)/g)
      return pieces
        .map((piece, i) => (i % 2 === 1 ? piece : sanitizeSegment(piece)))
        .join('')
    })
    .join('')
}
