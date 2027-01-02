<script setup>
import { computed, nextTick, onBeforeUnmount, ref, watch } from 'vue'
import { openNote, openStudyNote, state } from '../store.js'
import * as api from '../lib/api.js'
import { loadVditor } from '../lib/vditorLoader.js'
import { alertDialog } from '../dialog.js'
import { stripStudyProgressMarker } from '../lib/studyProgress.js'
import { parseQuotedContent } from '../lib/studyQuote.js'
import {
  cleanupMermaidDiagrams,
  renderMermaidDiagrams
} from '../lib/mermaidRender.js'
import Icon from './Icon.vue'
import ThinkingTicker from './ThinkingTicker.vue'

const props = defineProps({
  message: { type: Object, required: true },
  appendable: { type: Boolean, default: false },
  editable: { type: Boolean, default: false },
  recallable: { type: Boolean, default: false }
})
const emit = defineEmits(['append', 'edit', 'recall'])
const html = ref('')
const bubbleEl = ref(null)
const editEl = ref(null)
const editing = ref(false)
const draft = ref('')
let seq = 0
let renderTimer = null

function startEdit() {
  draft.value = props.message.content || ''
  editing.value = true
  nextTick(() => {
    editEl.value?.focus()
    const len = editEl.value?.value.length || 0
    editEl.value?.setSelectionRange(len, len)
  })
}

function cancelEdit() {
  editing.value = false
  draft.value = ''
}

function saveEdit() {
  const text = draft.value.trim()
  if (!text) return
  editing.value = false
  emit('edit', props.message.id, text)
}

async function renderMarkdown(md) {
  const current = ++seq
  try {
    const Vditor = await loadVditor()
    if (current !== seq) return
    const out = await Vditor.md2html(stripStudyProgressMarker(md || ''), {
      cdn: '/vditor',
      mode: 'dark',
      theme: { current: 'dark' },
      markdown: { sanitize: true }
    })
    if (current !== seq) return
    cleanupMermaidDiagrams(bubbleEl.value)
    html.value = out
    await nextTick()
    if (current === seq && bubbleEl.value) {
      Vditor.mathRender(bubbleEl.value, { cdn: '/vditor' })
      if (!props.message.streaming) renderMermaidDiagrams(bubbleEl.value)
    }
  } catch {
    if (current === seq) html.value = ''
  }
}

function scheduleStreamRender() {
  if (renderTimer != null) return
  renderTimer = setTimeout(() => {
    renderTimer = null
    renderMarkdown(props.message.content)
  }, 60)
}

watch(
  () => [
    props.message.content,
    props.message.role,
    props.message.error,
    props.message.streaming
  ],
  () => {
    if (props.message.role === 'assistant' && !props.message.error) {
      if (props.message.streaming) {
        scheduleStreamRender()
      } else {
        clearTimeout(renderTimer)
        renderTimer = null
        renderMarkdown(props.message.content)
      }
    } else {
      clearTimeout(renderTimer)
      renderTimer = null
      seq++
      html.value = ''
    }
  },
  { immediate: true }
)

onBeforeUnmount(() => {
  clearTimeout(renderTimer)
  cleanupMermaidDiagrams(bubbleEl.value)
})

const showAppend = computed(
  () =>
    props.appendable &&
    props.message.role === 'assistant' &&
    !props.message.error &&
    !props.message.streaming
)
const showUserActions = computed(
  () =>
    props.message.role === 'user' &&
    !editing.value &&
    (props.editable || props.recallable)
)
const showFoot = computed(
  () => Boolean(props.message.sources?.length) || showAppend.value || showUserActions.value
)
const thinkingActive = computed(
  () =>
    props.message.role === 'assistant' &&
    props.message.streaming &&
    !props.message.thinking_ms &&
    !props.message.error
)
const showThinking = computed(
  () =>
    thinkingActive.value ||
    (props.message.role === 'assistant' &&
      !props.message.error &&
      (props.message.thinking_ms || 0) > 0)
)
const thinkingSeconds = computed(() =>
  Math.max(1, Math.round((props.message.thinking_ms || 0) / 1000))
)
const quotedMessage = computed(() =>
  props.message.role === 'user'
    ? parseQuotedContent(props.message.content || '')
    : { quote: '', body: props.message.content || '' }
)

function openExternal(url) {
  api
    .openExternal(url)
    .catch((e) => alertDialog({ title: '无法打开链接', message: String(e) }))
}

function openLinkedNote(id) {
  if (state.mode === 'study') openStudyNote(id)
  else openNote(id)
}

function openSource(source) {
  if (source?.url) {
    openExternal(source.url)
    return
  }
  const id = source?.id ?? source?.note_id
  if (id != null) openLinkedNote(id)
}

function onHtmlClick(e) {
  const a = e.target.closest?.('a')
  if (!a) return
  const href = a.getAttribute('href') || ''
  const note = href.trim().match(/^note:(\d+)$/)
  if (note) {
    e.preventDefault()
    openLinkedNote(Number(note[1]))
    return
  }
  if (/^https?:\/\//i.test(href)) {
    e.preventDefault()
    openExternal(href)
  }
}
</script>

<template>
  <div class="msg" :class="[message.role, { error: message.error }]">
    <div v-if="showThinking" class="thinking-row">
      <template v-if="thinkingActive">
        <Icon name="sparkles" :size="12" class="thinking-icon" />
        <ThinkingTicker :text="message.reasoning || '思考中…'" />
      </template>
      <template v-else>
        <Icon name="sparkles" :size="12" class="thinking-done-icon" />
        <span class="thinking-done-text">已思考 {{ thinkingSeconds }} 秒</span>
      </template>
    </div>
    <template v-if="message.role === 'user' && editing">
      <textarea
        ref="editEl"
        v-model="draft"
        class="msg-edit"
        rows="3"
        autocomplete="off"
        aria-label="修改消息"
        @keydown.esc.stop.prevent="cancelEdit"
        @keydown.ctrl.enter.prevent="saveEdit"
      ></textarea>
      <div class="msg-edit-actions">
        <button class="ghost" @click="cancelEdit">取消</button>
        <button class="primary" :disabled="!draft.trim()" @click="saveEdit">保存并重发</button>
      </div>
    </template>
    <template v-else-if="message.role === 'assistant' && !message.error">
      <div
        v-if="html"
        ref="bubbleEl"
        class="bubble md"
        v-html="html"
        @click="onHtmlClick"
      ></div>
      <div v-else-if="message.content" class="bubble">{{ message.content }}</div>
    </template>
    <template v-else-if="message.role === 'user'">
      <div class="bubble user-bubble">
        <blockquote v-if="quotedMessage.quote" class="msg-quote">
          {{ quotedMessage.quote }}
        </blockquote>
        <div v-if="quotedMessage.body" class="msg-quote-body">{{ quotedMessage.body }}</div>
      </div>
    </template>
    <div v-else class="bubble">{{ message.content }}</div>
    <div v-if="!editing && showFoot" class="msg-foot">
      <details v-if="message.sources?.length" class="sources">
        <summary>参考 {{ message.sources.length }} 条</summary>
        <div class="sources-list">
          <a
            v-for="(s, i) in message.sources"
            :key="i"
            href="#"
            @click.prevent="openSource(s)"
            >[{{ i + 1 }}] {{ s.title || s.url || '未命名笔记' }}</a
          >
        </div>
      </details>
      <button
        v-if="showAppend"
        class="icon-btn msg-action"
        title="记入笔记"
        aria-label="记入笔记"
        @click="emit('append', message.content)"
      >
        <Icon name="note" :size="14" />
      </button>
      <template v-if="showUserActions">
        <button
          v-if="editable"
          class="icon-btn msg-action"
          title="修改并重发"
          aria-label="修改并重发"
          @click="startEdit"
        >
          <Icon name="edit" :size="14" />
        </button>
        <button
          v-if="recallable"
          class="icon-btn msg-action"
          title="撤回"
          aria-label="撤回"
          @click="emit('recall', message.id)"
        >
          <Icon name="undo" :size="14" />
        </button>
      </template>
    </div>
  </div>
</template>
