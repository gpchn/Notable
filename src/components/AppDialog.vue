<script setup>
import { nextTick, onBeforeUnmount, onMounted, ref, watch } from 'vue'
import { dialog } from '../dialog'

const inputEl = ref(null)
const okEl = ref(null)

function close(result) {
  const resolve = dialog.resolve
  dialog.open = false
  dialog.resolve = null
  resolve?.(result)
}

function onConfirm() {
  if (dialog.mode === 'prompt') {
    const value = dialog.value.trim()
    if (!value) return
    close(value)
  } else {
    close(true)
  }
}

function onKey(e) {
  if (!dialog.open) return
  if (e.key === 'Escape') {
    e.preventDefault()
    close(false)
  } else if (e.key === 'Enter' && dialog.mode !== 'prompt') {
    e.preventDefault()
    onConfirm()
  }
}

watch(
  () => dialog.open,
  (open) => {
    if (!open) return
    nextTick(() => {
      if (dialog.mode === 'prompt') {
        inputEl.value?.focus()
        inputEl.value?.select()
      } else {
        okEl.value?.focus()
      }
    })
  }
)

onMounted(() => window.addEventListener('keydown', onKey))
onBeforeUnmount(() => window.removeEventListener('keydown', onKey))
</script>

<template>
  <div v-if="dialog.open" class="modal-mask app-dialog" @click.self="close(false)">
    <div
      class="modal app-dialog-box"
      role="dialog"
      aria-modal="true"
      aria-labelledby="app-dialog-title"
    >
      <h3 id="app-dialog-title">{{ dialog.title }}</h3>
      <p v-if="dialog.message" class="hint">{{ dialog.message }}</p>
      <input
        v-if="dialog.mode === 'prompt'"
        ref="inputEl"
        v-model="dialog.value"
        :placeholder="dialog.placeholder"
        aria-label="输入内容"
        @keydown.enter.prevent="onConfirm"
        @keydown.esc.prevent="close(false)"
      />
      <div class="modal-actions">
        <button v-if="dialog.mode !== 'alert'" @click="close(false)">取消</button>
        <button
          ref="okEl"
          :class="dialog.danger ? 'danger' : 'primary'"
          :disabled="dialog.mode === 'prompt' && !dialog.value.trim()"
          @click="onConfirm"
        >
          {{ dialog.confirmText }}
        </button>
      </div>
    </div>
  </div>
</template>
