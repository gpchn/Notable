<script setup>
import { computed, onBeforeUnmount, ref, watch } from 'vue'
import {
  state,
  startStudy,
  sendStudyMessage,
  repairStudyNote,
  editStudyMessage,
  recallStudyMessage
} from '../store.js'
import { useChatScroll } from '../lib/useChatScroll.js'
import Icon from './Icon.vue'
import NoteEditor from './NoteEditor.vue'
import ChatBubble from './ChatBubble.vue'
import ThinkingTicker from './ThinkingTicker.vue'

const emit = defineEmits(['new-study'])
const q = ref('')
const drafts = new Map()
const chatEl = ref(null)
const msgsInner = ref(null)
const { showJump, jumpToBottom, forceBottom } = useChatScroll(chatEl, msgsInner)
const editorRef = ref(null)
const splitEl = ref(null)
const notesEl = ref(null)
const notice = ref('')
const repairing = ref(false)
let noticeTimer = null
let dragStartX = 0
let dragStartWidth = 0
let dragging = false

const savedWidth = Number(localStorage.getItem('notable.studyNoteWidth'))
const noteWidth = ref(Number.isFinite(savedWidth) && savedWidth >= 240 ? savedWidth : null)

const hasRealMessages = computed(() => state.studyMessages.some((m) => !m.error))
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
    q.value = target.content || ''
    drafts.set(sid, q.value)
  }
}

watch(
  () => state.studyCurrentId,
  (id, prevId) => {
    if (prevId != null) drafts.set(prevId, q.value)
    q.value = (id != null && drafts.get(id)) || ''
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
  if (!text || state.studyLoading || !state.studySession) return
  q.value = ''
  sendStudyMessage(text).then((ok) => {
    if (ok === false && !q.value) q.value = text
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

function appendToNote(content) {
  const ok = editorRef.value?.appendContent(content)
  if (!ok) return
  notice.value = `已追加到「${state.note?.title || '未命名笔记'}」（未保存）`
  clearTimeout(noticeTimer)
  noticeTimer = setTimeout(() => {
    notice.value = ''
  }, 2400)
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
  <div class="study-view">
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
    </div>
    <div v-if="!state.studySession" class="empty">
      <div class="empty-icon"><Icon name="study" :size="26" /></div>
      <p>选一个学习主题，让 AI 边讲边提问，直到你真正掌握。</p>
      <button class="primary" @click="emit('new-study')">
        <Icon name="plus" :size="15" /> 新建学习
      </button>
    </div>
    <div v-else ref="splitEl" class="study-work">
      <div class="study-chat">
        <div class="ai-scroll-wrap">
          <div ref="chatEl" class="ai-msgs study-msgs">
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
                <button class="primary" @click="onStart">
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
        <div class="ai-input study-input">
          <input
            v-model="q"
            autocomplete="off"
            placeholder="回答 AI 的问题，或说出你的疑惑…"
            aria-label="回复 AI 导学"
            @keydown.enter="onAskEnter"
          />
          <button
            class="send-btn"
            title="发送"
            aria-label="发送"
            :disabled="state.studyLoading || !q.trim()"
            @click="onSend"
          >
            <Icon name="send" :size="16" />
          </button>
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
  </div>
</template>
