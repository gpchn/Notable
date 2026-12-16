<script setup>
import { computed, ref } from 'vue'
import { state } from '../store.js'
import Icon from './Icon.vue'

const emit = defineEmits(['close', 'pick'])
const q = ref('')
const items = computed(() => {
  const s = q.value.trim().toLowerCase()
  return state.flat
    .filter((n) => !n.board_only)
    .filter((n) => !s || (n.title || '').toLowerCase().includes(s))
    .slice(0, 200)
})
</script>

<template>
  <div class="modal-mask" @click.self="emit('close')">
    <div
      class="modal link-picker"
      role="dialog"
      aria-modal="true"
      aria-labelledby="link-picker-title"
    >
      <h3 id="link-picker-title">插入笔记链接</h3>
      <div class="input-icon">
        <Icon name="search" :size="15" class="icon" />
        <input
          class="picker-search"
          v-model="q"
          placeholder="搜索标题…"
          aria-label="搜索标题"
          autofocus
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
