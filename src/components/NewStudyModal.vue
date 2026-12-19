<script setup>
import { computed, onBeforeUnmount, onMounted, ref } from 'vue'
import { state, createStudySession } from '../store.js'

const emit = defineEmits(['close'])
const title = ref('')
const goal = ref('')
const rootChoice = ref('new')
const creating = ref(false)
const titleEl = ref(null)

const noteOptions = computed(() =>
  state.flat
    .filter((n) => !n.board_only)
    .slice()
    .sort((a, b) => (a.title || '').localeCompare(b.title || '', 'zh-Hans-CN'))
)

const onKey = (e) => {
  if (e.defaultPrevented) return
  if (e.key === 'Escape' && !creating.value) emit('close')
}
onMounted(() => {
  window.addEventListener('keydown', onKey)
  titleEl.value?.focus()
})
onBeforeUnmount(() => window.removeEventListener('keydown', onKey))

async function submit() {
  const t = title.value.trim()
  if (!t || creating.value || state.studyLoading) return
  creating.value = true
  try {
    const rootNoteId = rootChoice.value === 'new' ? null : Number(rootChoice.value)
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
            placeholder="例如：Rust 所有权与借用"
            @keydown.enter.prevent="submit"
          />
        </div>
        <div class="settings-field">
          <label for="study-goal">学习目标（可选）</label>
          <input id="study-goal" v-model="goal" placeholder="例如：能解释并判断借用检查错误" />
        </div>
        <div class="settings-field">
          <label for="study-note">学习笔记</label>
          <select id="study-note" v-model="rootChoice">
            <option value="new">新建学习笔记（AI 自动命名）</option>
            <option v-for="n in noteOptions" :key="n.id" :value="String(n.id)">
              {{ n.title || '未命名笔记' }}
            </option>
          </select>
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
