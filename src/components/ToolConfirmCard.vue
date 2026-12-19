<script setup>
const props = defineProps({
  message: { type: Object, required: true }
})
const emit = defineEmits(['resolve'])
</script>

<template>
  <div class="tool-confirm" :class="[message.status, { pending: message.pending }]">
    <div class="tool-confirm-head">
      <span class="tool-confirm-title">{{ message.title }}</span>
      <span v-if="!message.pending" class="tool-confirm-state">
        <template v-if="message.status === 'cancelled'">已取消</template>
        <template v-else-if="message.status === 'done'">{{
          message.resultText || '已完成'
        }}</template>
        <template v-else-if="message.status === 'error'"
          >执行失败：{{ message.resultText || '' }}</template
        >
        <template v-else>正在执行…</template>
      </span>
    </div>
    <details v-if="message.pending" class="tool-confirm-preview" open>
      <summary>预览</summary>
      <pre>{{ message.message }}</pre>
    </details>
    <div v-if="message.pending" class="tool-confirm-actions">
      <button class="ghost" @click="emit('resolve', message.id, false)">取消</button>
      <button
        :class="message.danger ? 'danger' : 'primary'"
        @click="emit('resolve', message.id, true)"
      >
        {{ message.confirmText || '确认' }}
      </button>
    </div>
  </div>
</template>
