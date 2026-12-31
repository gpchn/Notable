<script setup>
import { nextTick, onBeforeUnmount, onMounted, ref, watch } from 'vue'

const props = defineProps({
  text: { type: String, default: '' }
})
const viewportEl = ref(null)
const contentEl = ref(null)
let frame = 0

function scrollToLatest() {
  if (!viewportEl.value || !contentEl.value) return
  const offset = Math.max(0, contentEl.value.scrollHeight - viewportEl.value.clientHeight)
  contentEl.value.style.transform = `translateY(-${offset}px)`
}

function scheduleScroll() {
  if (typeof requestAnimationFrame !== 'function') {
    scrollToLatest()
    return
  }
  cancelAnimationFrame(frame)
  frame = requestAnimationFrame(scrollToLatest)
}

watch(
  () => props.text,
  () => nextTick(scheduleScroll)
)
onMounted(() => nextTick(scheduleScroll))
onBeforeUnmount(() => {
  if (typeof cancelAnimationFrame === 'function') cancelAnimationFrame(frame)
})
</script>

<template>
  <div ref="viewportEl" class="thinking-viewport">
    <div ref="contentEl" class="thinking-content">{{ text }}</div>
  </div>
</template>
