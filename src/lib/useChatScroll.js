import { nextTick, onBeforeUnmount, onMounted, ref } from 'vue'

const BOTTOM_GAP = 24

export function useChatScroll(containerRef, contentRef) {
  const showJump = ref(false)
  let stuck = true
  let observer = null
  let frame = 0

  const sync = () => {
    const el = containerRef.value
    if (!el) return
    const gap = el.scrollHeight - el.scrollTop - el.clientHeight
    stuck = gap <= BOTTOM_GAP
    showJump.value = gap > BOTTOM_GAP
  }

  const stick = () => {
    const el = containerRef.value
    if (!el) return
    el.scrollTop = el.scrollHeight
    stuck = true
    showJump.value = false
  }

  const scheduleStick = () => {
    if (typeof requestAnimationFrame !== 'function') {
      stick()
      return
    }
    cancelAnimationFrame(frame)
    frame = requestAnimationFrame(stick)
  }

  const forceBottom = () => {
    stuck = true
    showJump.value = false
    nextTick(scheduleStick)
  }

  const jumpToBottom = () => {
    const el = containerRef.value
    if (!el) return
    el.scrollTop = el.scrollHeight
    stuck = true
    showJump.value = false
  }

  const onScroll = () => sync()

  onMounted(() => {
    const el = containerRef.value
    if (el) el.addEventListener('scroll', onScroll, { passive: true })
    if (typeof ResizeObserver === 'function' && contentRef.value) {
      observer = new ResizeObserver(() => {
        if (stuck) stick()
        else sync()
      })
      observer.observe(contentRef.value)
    }
    forceBottom()
  })

  onBeforeUnmount(() => {
    if (typeof cancelAnimationFrame === 'function') cancelAnimationFrame(frame)
    containerRef.value?.removeEventListener('scroll', onScroll)
    observer?.disconnect()
    observer = null
  })

  return { showJump, jumpToBottom, forceBottom }
}
