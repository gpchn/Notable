export function formatQuoteBlock(text) {
  const clean = String(text ?? '').replace(/\r\n?/g, '\n').trim()
  if (!clean) return ''
  return clean
    .split('\n')
    .map((line) => (line ? `> ${line}` : '>'))
    .join('\n')
}

export function buildQuotedContent(question, quoteText) {
  const q = String(question ?? '').trim()
  const quote = formatQuoteBlock(quoteText)
  if (!quote) return q
  return `${quote}\n\n${q || '请解释这段内容。'}`
}

export function parseQuotedContent(content) {
  const text = String(content ?? '').replace(/\r\n?/g, '\n')
  const lines = text.split('\n')
  if (!lines[0]?.startsWith('>')) return { quote: '', body: text }
  let i = 0
  const quoteLines = []
  while (i < lines.length && lines[i].startsWith('>')) {
    quoteLines.push(lines[i].replace(/^> ?/, ''))
    i++
  }
  if (i < lines.length && lines[i].trim() !== '') return { quote: '', body: text }
  while (i < lines.length && lines[i].trim() === '') i++
  return { quote: quoteLines.join('\n').trim(), body: lines.slice(i).join('\n').trim() }
}
