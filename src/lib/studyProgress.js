export function clampStudyProgress(value) {
  const n = Number(value)
  if (!Number.isFinite(n)) return 0
  return Math.max(0, Math.min(100, Math.round(n)))
}

const PROGRESS_PATTERNS = [
  /<!--\s*notable-progress\s*[:：]\s*(-?\d{1,3})\s*-->/gi,
  /【\s*(?:学习进度|进度)\s*】\s*[:：]?\s*(-?\d{1,3})\s*%?/g,
  /(?:^|\n)[ \t]*(?:notable-progress|学习进度)[ \t]*[:：][ \t]*(-?\d{1,3})[ \t]*%?[ \t]*(?=\n|$)/gi
]

export function stripStudyProgressMarker(raw) {
  let text = String(raw ?? '')
  for (const pattern of PROGRESS_PATTERNS) text = text.replace(pattern, '')
  return text.replace(/\s+$/, '')
}

export function extractStudyProgress(raw, previous = 0) {
  const text = String(raw ?? '')
  let progress = null
  for (const pattern of PROGRESS_PATTERNS) {
    for (const match of text.matchAll(pattern)) {
      progress = clampStudyProgress(match[1])
    }
  }
  return {
    content: stripStudyProgressMarker(text),
    progress: progress == null ? clampStudyProgress(previous) : progress
  }
}
