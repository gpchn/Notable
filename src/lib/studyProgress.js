export function clampStudyProgress(value) {
  const n = Number(value)
  if (!Number.isFinite(n)) return 0
  return Math.max(0, Math.min(100, Math.round(n)))
}

export function stripStudyProgressMarker(raw) {
  return String(raw ?? '')
    .replace(/<!--\s*notable-progress\s*[:：]\s*-?\d{1,3}\s*-->/gi, '')
    .replace(/\s+$/, '')
}

export function extractStudyProgress(raw, previous = 0) {
  const text = String(raw ?? '')
  const marker = /<!--\s*notable-progress\s*[:：]\s*(-?\d{1,3})\s*-->/gi
  let progress = null
  let match
  while ((match = marker.exec(text))) {
    progress = clampStudyProgress(match[1])
  }
  return {
    content: stripStudyProgressMarker(text),
    progress: progress == null ? clampStudyProgress(previous) : progress
  }
}
