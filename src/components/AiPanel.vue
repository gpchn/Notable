<script setup>
import { computed, ref, watch } from 'vue'
import {
  state,
  sendChatMessage,
  resolveToolConfirm,
  editChatMessage,
  recallChatMessage
} from '../store.js'
import { useChatScroll } from '../lib/useChatScroll.js'
import Icon from './Icon.vue'
import ChatBubble from './ChatBubble.vue'
import ThinkingTicker from './ThinkingTicker.vue'
import ToolConfirmCard from './ToolConfirmCard.vue'

const q = ref('')
const drafts = new Map()
const msgsEl = ref(null)
const msgsInner = ref(null)
const { showJump, jumpToBottom, forceBottom } = useChatScroll(msgsEl, msgsInner)
const currentTitle = computed(() => {
  const s = state.chatSessions.find((x) => x.id === state.chatCurrentId)
  return s?.title || 'AI 助手'
})
const lastUserId = computed(() => {
  for (let i = state.chatMessages.length - 1; i >= 0; i--) {
    const m = state.chatMessages[i]
    if (m.role === 'user') return m.id
  }
  return null
})

async function onEditMessage(id, content) {
  await editChatMessage(id, content)
}

async function onRecallMessage(id) {
  const sid = state.chatCurrentId
  const target = state.chatMessages.find((m) => m.id === id)
  const ok = await recallChatMessage(id)
  if (ok && target && state.chatCurrentId === sid) {
    q.value = target.content || ''
    drafts.set(sid, q.value)
  }
}

watch(
  () => state.chatCurrentId,
  (id, prevId) => {
    if (prevId != null) drafts.set(prevId, q.value)
    q.value = (id != null && drafts.get(id)) || ''
  }
)

watch(
  () => [state.chatCurrentId, state.chatMessages],
  forceBottom
)
watch(
  () => state.chatLoading,
  (loading) => {
    if (loading) forceBottom()
  }
)

function onAskEnter(e) {
  if (e.isComposing || e.keyCode === 229) return
  e.preventDefault()
  send()
}

function send() {
  const text = q.value.trim()
  if (!text || state.chatLoading) return
  q.value = ''
  sendChatMessage(text).then((ok) => {
    if (ok === false && !q.value) q.value = text
  })
}
</script>

<template>
  <div class="ai-view ai-main">
    <div class="view-head" data-tauri-drag-region>
      <span class="view-title">{{ currentTitle }}</span>
    </div>
    <div class="ai-scroll-wrap">
      <div ref="msgsEl" class="ai-msgs">
        <div ref="msgsInner" class="ai-msgs-inner">
          <template v-for="(m, i) in state.chatMessages" :key="m.id ?? i">
            <ToolConfirmCard
              v-if="m.role === 'confirm'"
              :message="m"
              @resolve="resolveToolConfirm"
            />
            <ChatBubble
              v-else
              :message="m"
              :editable="m.role === 'user' && !state.chatLoading"
              :recallable="m.role === 'user' && !state.chatLoading && m.id === lastUserId"
              @edit="onEditMessage"
              @recall="onRecallMessage"
            />
          </template>
          <div
            v-if="
              state.chatLoading &&
              !state.chatMessages.some(
                (m) => m.streaming || (m.role === 'confirm' && m.pending)
              )
            "
            class="msg assistant"
          >
            <div class="thinking-row">
              <Icon name="sparkles" :size="12" class="thinking-icon" />
              <ThinkingTicker text="思考中…" />
            </div>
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
    <div class="ai-input">
      <input
        v-model="q"
        autocomplete="off"
        placeholder="基于你的笔记提问…"
        aria-label="向 AI 提问"
        @keydown.enter="onAskEnter"
      />
      <button
        class="send-btn"
        title="发送"
        aria-label="发送"
        :disabled="state.chatLoading || !q.trim()"
        @click="send"
      >
        <Icon name="send" :size="16" />
      </button>
    </div>
  </div>
</template>
