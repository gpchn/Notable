export function matchSnippet(text, terms, max = 1800) {
  const src = text || ''
  if (!src) return ''
  const lower = src.toLowerCase()
  let best = null
  for (const term of terms || []) {
    if (term == null) continue
    const t = String(term).toLowerCase()
    if (!t) continue
    const at = lower.indexOf(t)
    if (at < 0) continue
    let count = 0
    let cursor = at
    while (cursor >= 0) {
      count++
      cursor = lower.indexOf(t, cursor + t.length)
    }
    // 优先稀有词，其次长词；比单纯取第一个匹配更能避开“我想/项目”之类噪声。
    if (
      !best ||
      count < best.count ||
      (count === best.count && t.length > best.length)
    ) {
      best = { at, count, length: t.length }
    }
  }
  if (!best) return src.slice(0, max)
  const start = Math.max(0, best.at - Math.floor(max / 4))
  return src.slice(start, start + max)
}
