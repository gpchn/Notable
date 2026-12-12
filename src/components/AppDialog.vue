<script setup>
import { nextTick, onBeforeUnmount, onMounted, ref, watch } from 'vue'
import { dialog } from '../dialog'

const inputEl = ref(null)
const okEl = ref(null)
const cancelEl = ref(null)
const boxEl = ref(null)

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

function maskClose() {
  close(dialog.choices ? null : false)
}

function onPromptEnter(e) {
  if (e.isComposing || e.keyCode === 229) return
  e.preventDefault()
  onConfirm()
}

function focusables() {
  if (!boxEl.value) return []
  return [...boxEl.value.querySelectorAll('button, input, [href], select, textarea, [tabindex]')].filter(
    (el) => !el.disabled && el.tabIndex !== -1
  )
}

function onKey(e) {
  if (!dialog.open) return
  if (e.key === 'Escape') {
    e.preventDefault()
    close(dialog.choices ? null : false)
  } else if (e.key === 'Tab') {
    const nodes = focusables()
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
  } else if (e.key === 'Enter' && !dialog.choices && dialog.mode !== 'prompt') {
    // 让聚焦的按钮自己处理 Enter，避免在“取消”上按 Enter 反而确认。
    if (e.target instanceof HTMLElement && e.target.closest('button')) return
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
      } else if (dialog.choices) {
        const buttons = boxEl.value?.querySelectorAll('.modal-actions button')
        buttons?.[buttons.length - 1]?.focus()
      } else if (dialog.danger) {
        cancelEl.value?.focus()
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
  <div v-if="dialog.open" class="modal-mask app-dialog" @click.self="maskClose">
    <div
      ref="boxEl"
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
        @keydown.enter="onPromptEnter"
        @keydown.esc.prevent="close(false)"
      />
      <div class="modal-actions">
        <template v-if="dialog.choices">
          <button
            v-for="choice in dialog.choices"
            :key="choice.value"
            :class="choice.class"
            @click="close(choice.value)"
          >
            {{ choice.label }}
          </button>
        </template>
        <template v-else>
          <button v-if="dialog.mode !== 'alert'" ref="cancelEl" @click="close(false)">取消</button>
          <button
            ref="okEl"
            :class="dialog.danger ? 'danger' : 'primary'"
            :disabled="dialog.mode === 'prompt' && !dialog.value.trim()"
            @click="onConfirm"
          >
            {{ dialog.confirmText }}
          </button>
        </template>
      </div>
    </div>
  </div>
</template>
