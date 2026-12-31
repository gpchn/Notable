<script setup>
import { computed, onBeforeUnmount, onMounted, ref } from 'vue'
import { state } from '../store.js'
import Icon from './Icon.vue'

const emit = defineEmits(['close', 'pick'])
const q = ref('')
const inputEl = ref(null)
const boxEl = ref(null)
const onKey = (e) => {
  if (e.defaultPrevented) return
  if (e.key === 'Escape') {
    e.preventDefault()
    emit('close')
    return
  }
  if (e.key !== 'Tab' || !boxEl.value) return
  const nodes = [...boxEl.value.querySelectorAll('button, input')].filter(
    (el) => !el.disabled && el.tabIndex !== -1
  )
  if (!nodes.length) return
  const first = nodes[0]
  const last = nodes[nodes.length - 1]
  if (!boxEl.value.contains(document.activeElement)) {
    e.preventDefault()
    first.focus()
  } else if (e.shiftKey && document.activeElement === first) {
    e.preventDefault()
    last.focus()
  } else if (!e.shiftKey && document.activeElement === last) {
    e.preventDefault()
    first.focus()
  }
}
onMounted(() => {
  window.addEventListener('keydown', onKey)
  inputEl.value?.focus()
})
onBeforeUnmount(() => window.removeEventListener('keydown', onKey))
const items = computed(() => {
  const s = q.value.trim().toLowerCase()
  return state.flat
    .filter((n) => !n.board_only && !n.external_path)
    .filter((n) => !s || (n.title || '').toLowerCase().includes(s))
    .slice(0, 200)
})
</script>

<template>
  <div class="modal-mask" @click.self="emit('close')">
    <div
      ref="boxEl"
      class="modal link-picker"
      role="dialog"
      aria-modal="true"
      aria-labelledby="link-picker-title"
    >
      <h3 id="link-picker-title">插入笔记链接</h3>
      <div class="input-icon">
        <Icon name="search" :size="15" class="icon" />
        <input
          ref="inputEl"
          class="picker-search"
          v-model="q"
          autocomplete="off"
          placeholder="搜索标题…"
          aria-label="搜索标题"
        />
      </div>
      <div class="picker-list">
        <div v-if="!items.length" class="picker-item">没有匹配的笔记</div>
        <div v-for="n in items" :key="n.id" class="picker-item" @click="emit('pick', n)">
          <Icon name="note" :size="14" /><span>{{ n.title || '未命名笔记' }}</span>
        </div>
      </div>
      <div class="modal-actions"><button @click="emit('close')">取消</button></div>
    </div>
  </div>
</template>
