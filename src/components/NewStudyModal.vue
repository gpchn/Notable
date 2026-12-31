<script setup>
import { computed, nextTick, onBeforeUnmount, onMounted, ref } from 'vue'
import { state, createStudySession } from '../store.js'
import Icon from './Icon.vue'

const emit = defineEmits(['close'])
const RECENT_LIMIT = 8
const title = ref('')
const goal = ref('')
const selectedId = ref(null)
const pickerOpen = ref(false)
const noteQuery = ref('')
const creating = ref(false)
const titleEl = ref(null)
const noteSearchEl = ref(null)

const noteOptions = computed(() =>
  state.flat
    .filter((n) => !n.board_only && !n.external_path)
    .slice()
    .sort((a, b) => (b.updated_at || 0) - (a.updated_at || 0))
)
const selectedNote = computed(
  () => state.flat.find((n) => n.id === selectedId.value) || null
)
const filteredNotes = computed(() => {
  const q = noteQuery.value.trim().toLowerCase()
  const list = q
    ? noteOptions.value.filter((n) => (n.title || '').toLowerCase().includes(q))
    : noteOptions.value
  return list.slice(0, q ? 20 : RECENT_LIMIT)
})

const onKey = (e) => {
  if (e.defaultPrevented) return
  if (e.key !== 'Escape') return
  if (pickerOpen.value && !creating.value) {
    e.preventDefault()
    pickerOpen.value = false
    return
  }
  if (!creating.value) emit('close')
}
onMounted(() => {
  window.addEventListener('keydown', onKey)
  titleEl.value?.focus()
})
onBeforeUnmount(() => window.removeEventListener('keydown', onKey))

function togglePicker() {
  if (creating.value) return
  pickerOpen.value = !pickerOpen.value
  if (pickerOpen.value) {
    noteQuery.value = ''
    nextTick(() => noteSearchEl.value?.focus())
  }
}

function choose(note) {
  selectedId.value = note?.id ?? null
  pickerOpen.value = false
  noteQuery.value = ''
}

function onTitleEnter(e) {
  if (e.isComposing || e.keyCode === 229) return
  e.preventDefault()
  submit()
}

async function submit() {
  const t = title.value.trim()
  if (!t || creating.value || state.studyLoading) return
  creating.value = true
  try {
    const rootNoteId = selectedNote.value?.id ?? null
    const id = await createStudySession({
      title: t,
      goal: goal.value.trim(),
      rootNoteId
    })
    if (id != null) emit('close')
  } finally {
    creating.value = false
  }
}
</script>

<template>
  <div class="modal-mask" @click.self="!creating && emit('close')">
    <div
      class="modal settings-modal new-study-modal"
      role="dialog"
      aria-modal="true"
      aria-labelledby="new-study-title"
    >
      <div class="settings-head">
        <h3 id="new-study-title">新建学习</h3>
      </div>
      <div class="settings-group">
        <div class="settings-field">
          <label for="study-topic">学习内容</label>
          <input
            id="study-topic"
            ref="titleEl"
            v-model="title"
            autocomplete="off"
            placeholder="例如：Rust 所有权与借用"
            @keydown.enter="onTitleEnter"
          />
        </div>
        <div class="settings-field">
          <label for="study-goal">学习目标（可选）</label>
          <input
            id="study-goal"
            v-model="goal"
            autocomplete="off"
            placeholder="例如：能解释并判断借用检查错误"
          />
        </div>
        <div class="settings-field">
          <span class="settings-field-label">学习笔记</span>
          <button
            type="button"
            class="study-note-trigger"
            :aria-expanded="pickerOpen"
            aria-haspopup="dialog"
            @click="togglePicker"
          >
            <span class="study-note-trigger-icon">
              <Icon :name="selectedNote ? 'note' : 'plus'" :size="15" />
            </span>
            <span class="study-note-trigger-text">
              <strong>{{ selectedNote ? selectedNote.title || '未命名笔记' : '新建学习笔记' }}</strong>
            </span>
            <Icon
              name="chevron-down"
              :size="14"
              class="study-note-trigger-arrow"
              :class="{ open: pickerOpen }"
            />
          </button>
          <div v-if="pickerOpen" class="study-note-picker">
            <div class="input-icon study-note-search">
              <Icon name="search" :size="15" class="icon" />
              <input
                ref="noteSearchEl"
                v-model="noteQuery"
                autocomplete="off"
                placeholder="搜索笔记标题…"
                aria-label="搜索要关联的学习笔记"
              />
            </div>
            <div class="picker-list study-note-list">
              <button
                type="button"
                class="picker-item study-note-item"
                :class="{ selected: selectedId == null }"
                @click="choose(null)"
              >
                <Icon name="plus" :size="14" />
                <span class="study-note-item-title">新建学习笔记</span>
                <Icon
                  v-if="selectedId == null"
                  name="check"
                  :size="13"
                  class="study-note-item-check"
                />
              </button>
              <button
                v-for="n in filteredNotes"
                :key="n.id"
                type="button"
                class="picker-item study-note-item"
                :class="{ selected: selectedId === n.id }"
                @click="choose(n)"
              >
                <Icon name="note" :size="14" />
                <span class="study-note-item-title">{{ n.title || '未命名笔记' }}</span>
                <Icon
                  v-if="selectedId === n.id"
                  name="check"
                  :size="13"
                  class="study-note-item-check"
                />
              </button>
              <div v-if="noteQuery.trim() && !filteredNotes.length" class="study-note-empty">
                没有匹配的笔记
              </div>
            </div>
          </div>
        </div>
      </div>
      <div class="modal-actions settings-actions">
        <button class="ghost" :disabled="creating" @click="emit('close')">取消</button>
        <button
          class="primary"
          :disabled="creating || !title.trim() || state.studyLoading"
          @click="submit"
        >
          开始学习
        </button>
      </div>
    </div>
  </div>
</template>
