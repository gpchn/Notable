<script setup>
import { computed } from 'vue'
import { state, resolvePendingWrites } from '../store.js'
import Icon from './Icon.vue'

const pendingCount = computed(
  () => state.pendingWrites.filter((w) => w.status === 'pending').length
)
const running = computed(() => state.pendingWrites.some((w) => w.status === 'running'))
function sourceLabel(item) {
  if (item.source !== 'mcp') return 'AI 助手'
  return item.client ? `MCP · ${item.client}` : 'MCP'
}
</script>

<template>
  <div v-if="state.pendingWrites.length" class="write-queue" role="region" aria-label="待确认写入队列">
    <div class="write-queue-head">
      <span class="write-queue-title">
        <Icon name="check-square" :size="14" /> 待确认写入
      </span>
      <span class="write-queue-count">{{ pendingCount }} 项</span>
    </div>
    <div class="write-queue-list">
      <details v-for="item in state.pendingWrites" :key="item.id" class="write-queue-item">
        <summary>
          <span class="write-queue-source">{{ sourceLabel(item) }}</span>
          <span class="write-queue-item-title" :class="{ danger: item.danger }">
            {{ item.title }}
          </span>
          <span v-if="item.status === 'running'" class="write-queue-running">执行中…</span>
        </summary>
        <pre class="write-queue-preview">{{ item.message }}</pre>
      </details>
    </div>
    <div class="write-queue-actions">
      <button
        class="ghost"
        :disabled="running || !pendingCount"
        @click="resolvePendingWrites(false)"
      >
        全部拒绝
      </button>
      <button
        class="primary"
        :disabled="running || !pendingCount"
        @click="resolvePendingWrites(true)"
      >
        全部确认{{ pendingCount ? ` (${pendingCount})` : '' }}
      </button>
    </div>
  </div>
</template>
