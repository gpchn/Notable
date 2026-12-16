let flusher = null
let pendingChecker = null
let discarder = null

export function setFlusher(fn, hasPending, discard) {
  flusher = fn
  pendingChecker = hasPending
  discarder = discard
}

export function clearFlusher(fn) {
  if (flusher !== fn) return
  flusher = null
  pendingChecker = null
  discarder = null
}

export const hasPendingChanges = () => (pendingChecker ? pendingChecker() : false)
export const flushPending = async () => !flusher || (await flusher()) !== false
export const discardPending = () => discarder?.()
