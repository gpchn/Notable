<script setup>
import { onBeforeUnmount, onMounted, ref } from 'vue'
import { state } from '../store'
import * as api from '../lib/api'
import Icon from './Icon.vue'

const emit = defineEmits(['close'])
const baseUrl = ref('')
const model = ref('')
const apiKey = ref('')
const saving = ref(false)
const error = ref('')

function onKey(e) {
  if (e.key === 'Escape') emit('close')
}

onMounted(async () => {
  state.aiConfig = await api.getAiConfig()
  baseUrl.value = state.aiConfig.base_url
  model.value = state.aiConfig.model
  window.addEventListener('keydown', onKey)
})

onBeforeUnmount(() => window.removeEventListener('keydown', onKey))

async function save() {
  saving.value = true
  error.value = ''
  try {
    await api.saveAiConfig(baseUrl.value.trim(), model.value.trim())
    if (apiKey.value.trim()) await api.saveApiKey(apiKey.value.trim())
    state.aiConfig = await api.getAiConfig()
    emit('close')
  } catch (e) {
    error.value = String(e)
  } finally {
    saving.value = false
  }
}
</script>

<template>
  <div class="modal-mask" @click.self="emit('close')">
    <div class="modal" role="dialog" aria-modal="true" aria-labelledby="ai-settings-title">
      <h3 id="ai-settings-title">AI 设置</h3>
      <label for="ai-base">接口地址（base URL）</label>
      <input id="ai-base" v-model="baseUrl" placeholder="https://api.deepseek.com/v1" />
      <label for="ai-model">模型</label>
      <input id="ai-model" v-model="model" placeholder="deepseek-chat" />
      <label for="ai-key">API Key</label>
      <input
        id="ai-key"
        v-model="apiKey"
        type="password"
        autocomplete="off"
        placeholder="留空则不修改已保存的 Key"
      />
      <p class="hint">
        Key 存进 Windows 凭据管理器，不写进数据库。兼容任何 OpenAI 风格的 /chat/completions 接口。
      </p>
      <p v-if="error" class="hint" style="color: var(--danger)">{{ error }}</p>
      <div class="modal-actions">
        <button @click="emit('close')">取消</button>
        <button class="primary" :disabled="saving" @click="save">
          <Icon name="check" :size="14" /> 保存
        </button>
      </div>
    </div>
  </div>
</template>
