export function clampStudyProgress(value) {
  const n = Number(value)
  if (!Number.isFinite(n)) return 0
  return Math.max(0, Math.min(100, Math.round(n)))
}

const PROGRESS_PATTERNS = [/【学习进度】\s*(-?\d{1,3})\s*%?/g]

export function stripStudyProgressMarker(raw) {
  let text = String(raw ?? '')
  for (const pattern of PROGRESS_PATTERNS) text = text.replace(pattern, '')
  return text.replace(/\s+$/, '')
}

export function findStudyProgress(raw) {
  const text = String(raw ?? '')
  let progress = null
  for (const pattern of PROGRESS_PATTERNS) {
    for (const match of text.matchAll(pattern)) {
      progress = clampStudyProgress(match[1])
    }
  }
  return progress
}

export function extractStudyProgress(raw, previous = 0) {
  const text = String(raw ?? '')
  const found = findStudyProgress(text)
  return {
    content: stripStudyProgressMarker(text),
    progress: found == null ? clampStudyProgress(previous) : found
  }
}
