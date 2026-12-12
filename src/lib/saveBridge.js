let flusher = null
let pendingChecker = null
let discarder = null

export function setFlusher(fn, hasPending, discard) {
  flusher = fn
  pendingChecker = hasPending
  discarder = discard
}

export function clearFlusher(fn) {
  if (flusher === fn) {
    flusher = null
    pendingChecker = null
    discarder = null
  }
}

export function hasPendingChanges() {
  return pendingChecker ? pendingChecker() : false
}

export async function flushPending() {
  if (!flusher) return true
  return (await flusher()) !== false
}

export function discardPending() {
  discarder?.()
}
