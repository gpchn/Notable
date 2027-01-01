let flusher = null
let pendingChecker = null
let discarder = null
let savingWaiter = null

export function setFlusher(fn, hasPending, discard, waitSaving) {
  flusher = fn
  pendingChecker = hasPending
  discarder = discard
  savingWaiter = waitSaving || null
}

export function clearFlusher(fn) {
  if (flusher !== fn) return
  flusher = null
  pendingChecker = null
  discarder = null
  savingWaiter = null
}

export const hasPendingChanges = () => (pendingChecker ? pendingChecker() : false)
export const flushPending = async () => !flusher || (await flusher()) !== false
export const discardPending = () => discarder?.()
export const waitForSaving = () => (savingWaiter ? savingWaiter() : null)
