<script setup>
import { nextTick, ref, watch } from 'vue'
import Vditor from 'vditor'
import { openNote } from '../store'
import * as api from '../lib/api'
import { retrieve, SYSTEM_PROMPT } from '../lib/ai'
import Icon from './Icon.vue'

const messages = ref([])
const q = ref('')
const loading = ref(false)
const msgsEl = ref(null)

function scrollBottom() {
  nextTick(() => {
    if (msgsEl.value) msgsEl.value.scrollTop = msgsEl.value.scrollHeight
  })
}
watch(() => messages.value.length, scrollBottom)

function onAskEnter(e) {
  if (e.isComposing || e.keyCode === 229) return
  e.preventDefault()
  send()
}

async function renderMarkdown(md) {
  try {
    return await Vditor.md2html(md, {
      cdn: '/vditor',
      mode: 'dark',
      markdown: { sanitize: true }
    })
  } catch {
    return ''
  }
}

async function send() {
  const question = q.value.trim()
  if (!question || loading.value) return
  const previous = [...messages.value].reverse().find((m) => m.role === 'user')?.content || ''
  const history = messages.value.slice(-8).map(({ role, content }) => ({ role, content }))
  q.value = ''
  messages.value.push({ role: 'user', content: question })
  loading.value = true
  scrollBottom()
  try {
    const hits = await retrieve(question, previous)
    if (!hits.length) {
      messages.value.push({ role: 'assistant', content: '你的笔记里没有写到这个。', sources: [] })
      return
    }
    const ctx = hits
      .map(
        (h, i) =>
          `【${i + 1}】${h.title || '未命名笔记'}\n${h.snippet || (h.content || '').slice(0, 1800)}`
      )
      .join('\n\n')
    const answer = await api.aiChat([
      { role: 'system', content: SYSTEM_PROMPT },
      ...history,
      {
        role: 'user',
        content: `以下是检索到的笔记片段：\n\n${ctx}\n\n问题：${question}`
      }
    ])
    const html = await renderMarkdown(answer)
    messages.value.push({
      role: 'assistant',
      content: answer,
      html,
      sources: hits.map((h) => ({ id: h.id, title: h.title }))
    })
  } catch (e) {
    messages.value.push({ role: 'assistant', content: '出错了：' + String(e) })
  } finally {
    loading.value = false
    scrollBottom()
  }
}

function clear() {
  messages.value = []
}

function onAnswerClick(e) {
  const a = e.target.closest?.('a')
  if (!a) return
  e.preventDefault()
  const href = a.getAttribute('href') || ''
  const note = href.match(/note:(\d+)/)
  if (note) {
    openNote(Number(note[1]), true)
    return
  }
  if (/^https?:\/\//i.test(href)) api.openExternal(href).catch(() => {})
}
</script>

<template>
  <div class="ai-view">
    <div class="side-head" data-tauri-drag-region>
      <span>AI 助手</span>
      <span class="side-head-actions">
        <button class="icon-btn" title="清空对话" aria-label="清空对话" @click="clear">
          <Icon name="trash" :size="14" />
        </button>
      </span>
    </div>
    <div class="ai-msgs" ref="msgsEl">
      <div v-for="(m, i) in messages" :key="i" class="msg" :class="m.role">
        <div
          v-if="m.role === 'assistant' && m.html"
          class="bubble md"
          v-html="m.html"
          @click="onAnswerClick"
        ></div>
        <div v-else class="bubble">{{ m.content }}</div>
        <div class="sources" v-if="m.role === 'assistant' && m.sources?.length">
          <span>参考</span>
          <a
            v-for="(s, si) in m.sources"
            :key="s.id"
            href="#"
            @click.prevent="openNote(s.id, true)"
          >
            [{{ si + 1 }}] {{ s.title || '未命名笔记' }}
          </a>
        </div>
      </div>
      <div v-if="loading" class="msg assistant"><div class="bubble">思考中…</div></div>
    </div>
    <div class="ai-input">
      <input
        v-model="q"
        placeholder="基于你的笔记提问…"
        aria-label="向 AI 提问"
        @keydown.enter="onAskEnter"
      />
      <button
        class="send-btn"
        title="发送"
        aria-label="发送"
        :disabled="loading || !q.trim()"
        @click="send"
      >
        <Icon name="send" :size="16" />
      </button>
    </div>
  </div>
</template>
