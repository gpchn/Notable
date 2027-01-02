<script setup>
import { computed, nextTick, onBeforeUnmount, ref, watch } from 'vue'
import {
  state,
  startStudy,
  sendStudyMessage,
  repairStudyNote,
  editStudyMessage,
  recallStudyMessage
} from '../store.js'
import { useChatScroll } from '../lib/useChatScroll.js'
import { clampStudyProgress } from '../lib/studyProgress.js'
import { buildQuotedContent, parseQuotedContent } from '../lib/studyQuote.js'
import Icon from './Icon.vue'
import NoteEditor from './NoteEditor.vue'
import ChatBubble from './ChatBubble.vue'
import ThinkingTicker from './ThinkingTicker.vue'

const emit = defineEmits(['new-study'])
const q = ref('')
const inputEl = ref(null)
const drafts = new Map()
const chatEl = ref(null)
const msgsInner = ref(null)
const { showJump, jumpToBottom, forceBottom } = useChatScroll(chatEl, msgsInner)
const editorRef = ref(null)
const splitEl = ref(null)
const notesEl = ref(null)
const notice = ref('')
const repairing = ref(false)
const selectionAction = ref(null)
const quoteDraft = ref(null)
let noticeTimer = null
let dragStartX = 0
let dragStartWidth = 0
let dragging = false

const savedWidth = Number(localStorage.getItem('notable.studyNoteWidth'))
const noteWidth = ref(Number.isFinite(savedWidth) && savedWidth >= 240 ? savedWidth : null)

const hasRealMessages = computed(() => state.studyMessages.some((m) => !m.error))
const studyProgress = computed(() => clampStudyProgress(state.studySession?.progress))
const lastStudyUserId = computed(() => {
  for (let i = state.studyMessages.length - 1; i >= 0; i--) {
    const m = state.studyMessages[i]
    if (m.role === 'user') return m.id
  }
  return null
})

async function onEditStudyMessage(id, content) {
  await editStudyMessage(id, content)
}

async function onRecallStudyMessage(id) {
  const sid = state.studyCurrentId
  const target = state.studyMessages.find((m) => m.id === id)
  const ok = await recallStudyMessage(id)
  if (ok && target && state.studyCurrentId === sid) {
    const parsed = parseQuotedContent(target.content || '')
    q.value = parsed.body
    quoteDraft.value = parsed.quote ? { text: parsed.quote } : null
    drafts.set(sid, q.value)
  }
}

watch(
  () => state.studyCurrentId,
  (id, prevId) => {
    if (prevId != null) drafts.set(prevId, q.value)
    q.value = (id != null && drafts.get(id)) || ''
    selectionAction.value = null
    quoteDraft.value = null
  }
)
const notesStyle = computed(() => {
  if (noteWidth.value == null) return { flex: '0 0 42%' }
  return { flex: `0 0 ${noteWidth.value}px`, width: `${noteWidth.value}px` }
})

watch(
  () => [state.studyCurrentId, state.studyMessages],
  forceBottom
)
watch(
  () => state.studyLoading,
  (loading) => {
    if (loading) forceBottom()
  }
)

function onSend() {
  const text = q.value.trim()
  const quote = quoteDraft.value?.text || ''
  if ((!text && !quote) || state.studyLoading || !state.studySession) return
  const content = buildQuotedContent(text, quote)
  q.value = ''
  quoteDraft.value = null
  clearSelectionAction()
  sendStudyMessage(content).then((ok) => {
    if (ok === false && !q.value) {
      q.value = text
      quoteDraft.value = quote ? { text: quote } : null
    }
  })
}

function onAskEnter(e) {
  if (e.isComposing || e.keyCode === 229) return
  e.preventDefault()
  onSend()
}

function onStart() {
  if (state.studyLoading) return
  startStudy()
}

async function onRepair() {
  if (repairing.value || !state.studySession) return
  repairing.value = true
  try {
    await repairStudyNote(state.studySession.id)
  } finally {
    repairing.value = false
  }
}

function showNotice(text) {
  notice.value = text
  clearTimeout(noticeTimer)
  noticeTimer = setTimeout(() => {
    notice.value = ''
  }, 2400)
}

function appendToNote(content) {
  const ok = editorRef.value?.appendContent(content)
  if (!ok) return false
  return true
}

function clearNativeSelection() {
  clearSelectionAction()
  window.getSelection()?.removeAllRanges()
}

async function copySelectedText() {
  const text = selectionAction.value?.text
  if (!text) return
  try {
    await navigator.clipboard.writeText(text)
    showNotice('已复制选中内容')
    clearNativeSelection()
  } catch (e) {
    showNotice('复制失败：' + String(e))
  }
}

function quoteSelectedText() {
  const text = selectionAction.value?.text
  if (!text) return
  quoteDraft.value = { text }
  clearNativeSelection()
  nextTick(() => inputEl.value?.focus())
}

function clearSelectionAction() {
  selectionAction.value = null
}

function inAssistantBubble(node) {
  const el = node?.nodeType === 1 ? node : node?.parentElement
  return Boolean(el?.closest?.('.msg.assistant .bubble'))
}

function onMsgsSelection() {
  if (!state.note || !editorRef.value) {
    clearSelectionAction()
    return
  }
  const sel = window.getSelection()
  if (!sel || sel.isCollapsed || !sel.rangeCount) {
    clearSelectionAction()
    return
  }
  const text = sel.toString().trim()
  if (!text || !inAssistantBubble(sel.anchorNode) || !inAssistantBubble(sel.focusNode)) {
    clearSelectionAction()
    return
  }
  const rect = sel.getRangeAt(0).getBoundingClientRect()
  if (!rect || (rect.width === 0 && rect.height === 0)) {
    clearSelectionAction()
    return
  }
  const width = 218
  const left = Math.max(8, Math.min(window.innerWidth - width - 8, rect.left + rect.width / 2 - width / 2))
  const top = rect.top > 52 ? rect.top - 38 : Math.min(window.innerHeight - 46, rect.bottom + 8)
  selectionAction.value = { text, left, top }
}

function onStudyMouseDown(e) {
  if (e.button === 0 && !e.target.closest?.('.study-selection-action')) {
    clearSelectionAction()
  }
}

function insertSelectionToNote() {
  const text = selectionAction.value?.text
  if (!text) return
  if (appendToNote(text)) clearNativeSelection()
}

function startDrag(e) {
  if (e.button !== 0) return
  e.preventDefault()
  dragging = true
  dragStartX = e.clientX
  dragStartWidth = notesEl.value?.getBoundingClientRect().width || 300
  try {
    e.currentTarget.setPointerCapture(e.pointerId)
  } catch {}
  window.addEventListener('pointermove', onDragMove)
  window.addEventListener('pointerup', stopDrag)
  window.addEventListener('pointercancel', stopDrag)
  window.addEventListener('blur', stopDrag)
  document.body.style.cursor = 'col-resize'
  document.body.style.userSelect = 'none'
}

function onDragMove(e) {
  if (!dragging || !splitEl.value) return
  const total = splitEl.value.clientWidth
  const maxNote = Math.max(240, total - 280)
  const next = dragStartWidth - (e.clientX - dragStartX)
  noteWidth.value = Math.max(240, Math.min(maxNote, next))
}

function stopDrag() {
  if (!dragging) return
  dragging = false
  window.removeEventListener('pointermove', onDragMove)
  window.removeEventListener('pointerup', stopDrag)
  window.removeEventListener('pointercancel', stopDrag)
  window.removeEventListener('blur', stopDrag)
  document.body.style.cursor = ''
  document.body.style.userSelect = ''
  if (noteWidth.value != null) {
    try {
      localStorage.setItem('notable.studyNoteWidth', String(Math.round(noteWidth.value)))
    } catch {}
  }
}

onBeforeUnmount(() => {
  clearTimeout(noticeTimer)
  stopDrag()
})
</script>

<template>
  <div class="study-view" data-guide="study-view" @mousedown="onStudyMouseDown">
    <div class="view-head study-head" data-tauri-drag-region>
      <template v-if="state.studySession">
        <span class="view-title">{{ state.studySession.title }}</span>
        <span
          v-if="state.studySession.goal"
          class="study-goal"
          :title="state.studySession.goal"
          >{{ state.studySession.goal }}</span
        >
      </template>
      <span v-else class="view-title">AI 导学</span>
      <span v-if="state.studySession" class="study-head-progress-value">
        {{ studyProgress }}%
      </span>
      <span
        v-if="state.studySession"
        class="study-head-progress"
        role="progressbar"
        aria-label="学习进度"
        aria-valuemin="0"
        aria-valuemax="100"
        :aria-valuenow="studyProgress"
      >
        <span
          class="study-head-progress-fill"
          :style="{ width: studyProgress + '%' }"
        ></span>
      </span>
    </div>
    <div v-if="!state.studySession" class="empty">
      <div class="empty-icon"><Icon name="study" :size="26" /></div>
      <p data-guide-avoid>选一个学习主题，让 AI 边讲边提问，直到你真正掌握。</p>
      <button class="primary" data-guide-avoid @click="emit('new-study')">
        <Icon name="plus" :size="15" /> 新建学习
      </button>
    </div>
    <div v-else ref="splitEl" class="study-work">
      <div class="study-chat">
        <div class="ai-scroll-wrap">
          <div
            ref="chatEl"
            class="ai-msgs study-msgs"
            @mouseup="onMsgsSelection"
            @keyup="onMsgsSelection"
            @scroll="clearSelectionAction"
          >
            <div ref="msgsInner" class="ai-msgs-inner">
              <div v-if="state.studyHiddenNotice" class="study-hidden-notice">
                <Icon name="eye-off" :size="12" /> {{ state.studyHiddenNotice }}
              </div>
              <ChatBubble
                v-for="(m, i) in state.studyMessages"
                :key="m.id ?? i"
                :message="m"
                :appendable="Boolean(state.note)"
                :editable="m.role === 'user' && !state.studyLoading"
                :recallable="
                  m.role === 'user' && !state.studyLoading && m.id === lastStudyUserId
                "
                @append="appendToNote"
                @edit="onEditStudyMessage"
                @recall="onRecallStudyMessage"
              />
              <div
                v-if="state.studyLoading && !state.studyMessages.some((m) => m.streaming)"
                class="msg assistant"
              >
                <div class="thinking-row">
                  <Icon name="sparkles" :size="12" class="thinking-icon" />
                  <ThinkingTicker text="思考中…" />
                </div>
              </div>
              <div v-if="!state.studyLoading && !hasRealMessages" class="study-start">
                <button class="primary" data-guide-avoid @click="onStart">
                  <Icon name="sparkles" :size="14" /> 开始学习
                </button>
              </div>
            </div>
          </div>
          <button
            v-if="showJump"
            type="button"
            class="chat-jump-btn icon-btn"
            title="跳到末尾"
            aria-label="跳到末尾"
            @click="jumpToBottom"
          >
            <Icon name="chevron-down" :size="16" />
          </button>
        </div>
        <div class="study-input">
          <div v-if="quoteDraft" class="study-quote-draft">
            <div class="study-quote-draft-head">
              <span><Icon name="quote" :size="12" /> 引用 AI 回答</span>
              <button
                class="study-quote-remove"
                title="移除引用"
                aria-label="移除引用"
                @click="quoteDraft = null"
              >
                <Icon name="x" :size="12" />
              </button>
            </div>
            <div class="study-quote-draft-text">{{ quoteDraft.text }}</div>
          </div>
          <div class="ai-input study-input-row">
            <input
              ref="inputEl"
              v-model="q"
              autocomplete="off"
              :placeholder="quoteDraft ? '针对引用内容提问（可留空直接发送）…' : '回答 AI 的问题，或说出你的疑惑…'"
              aria-label="回复 AI 导学"
              @keydown.enter="onAskEnter"
            />
            <button
              class="send-btn"
              title="发送"
              aria-label="发送"
              :disabled="state.studyLoading || (!q.trim() && !quoteDraft)"
              @click="onSend"
            >
              <Icon name="send" :size="16" />
            </button>
          </div>
        </div>
      </div>
      <div
        class="study-splitter"
        role="separator"
        aria-orientation="vertical"
        aria-label="调整笔记面板宽度"
        @pointerdown="startDrag"
      ></div>
      <div ref="notesEl" class="study-notes" :style="notesStyle">
        <NoteEditor v-if="state.note" ref="editorRef" embedded />
        <div v-else class="study-note-empty">
          <div class="empty-icon"><Icon name="book-open" :size="24" /></div>
          <p>关联的学习笔记不存在或已删除</p>
          <button class="primary" :disabled="repairing" @click="onRepair">
            新建学习笔记
          </button>
        </div>
      </div>
      <div v-if="notice" class="study-notice">{{ notice }}</div>
    </div>
    <div
      v-if="selectionAction"
      class="study-selection-action"
      :style="{ left: selectionAction.left + 'px', top: selectionAction.top + 'px' }"
      @mousedown.prevent
    >
      <button class="selection-action-primary" @click="insertSelectionToNote">
        <Icon name="note" :size="13" /> 插入笔记
      </button>
      <button @click="copySelectedText">
        <Icon name="copy" :size="13" /> 复制
      </button>
      <button @click="quoteSelectedText">
        <Icon name="quote" :size="13" /> 引用
      </button>
    </div>
  </div>
</template>
