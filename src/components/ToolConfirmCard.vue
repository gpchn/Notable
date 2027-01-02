<script setup>
defineProps({
  message: { type: Object, required: true }
})
</script>

<template>
  <div class="tool-confirm" :class="[message.status, { pending: message.pending }]">
    <div class="tool-confirm-head">
      <span class="tool-confirm-title">{{ message.title }}</span>
      <span v-if="message.status === 'running'" class="tool-confirm-state">正在执行…</span>
      <span v-else-if="message.pending" class="tool-confirm-state">等待确认</span>
      <span v-else class="tool-confirm-state">
        <template v-if="message.status === 'cancelled'">已取消</template>
        <template v-else-if="message.status === 'done'">{{
          message.resultText || '已完成'
        }}</template>
        <template v-else-if="message.status === 'error'"
          >执行失败：{{ message.resultText || '' }}</template
        >
      </span>
    </div>
    <details v-if="message.pending" class="tool-confirm-preview">
      <summary>预览</summary>
      <pre>{{ message.message }}</pre>
    </details>
  </div>
</template>
