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
  try {
    state.aiConfig = await api.getAiConfig()
    baseUrl.value = state.aiConfig.base_url
    model.value = state.aiConfig.model
  } catch (e) {
    error.value = String(e)
  }
  window.addEventListener('keydown', onKey)
})

onBeforeUnmount(() => window.removeEventListener('keydown', onKey))

async function save() {
  error.value = ''
  if (!baseUrl.value.trim() || !model.value.trim()) {
    error.value = '接口地址和模型不能为空'
    return
  }
  saving.value = true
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

async function clearKey() {
  saving.value = true
  error.value = ''
  try {
    await api.saveApiKey('')
    apiKey.value = ''
    state.aiConfig = await api.getAiConfig()
  } catch (e) {
    error.value = String(e)
  } finally {
    saving.value = false
  }
}

async function openDataDir() {
  error.value = ''
  try {
    await api.openDataDir()
  } catch (e) {
    error.value = String(e)
  }
}
</script>

<template>
  <div class="modal-mask" @click.self="emit('close')">
    <div
      class="modal settings-modal"
      role="dialog"
      aria-modal="true"
      aria-labelledby="ai-settings-title"
    >
      <div class="settings-head">
        <h3 id="ai-settings-title">AI 设置</h3>
        <p class="settings-sub">配置 OpenAI 兼容接口；Key 只保存在 Windows 凭据管理器。</p>
      </div>

      <div class="settings-group">
        <span class="settings-group-title">连接</span>
        <div class="settings-field">
          <label for="ai-base">接口地址</label>
          <input id="ai-base" v-model="baseUrl" placeholder="https://api.deepseek.com/v1" />
          <span class="field-hint">
            兼容 OpenAI 风格接口；填到 /v1 即可，完整的 /chat/completions 会自动去掉。
          </span>
        </div>
        <div class="settings-field">
          <label for="ai-model">模型</label>
          <input id="ai-model" v-model="model" placeholder="deepseek-chat" />
          <span class="field-hint">服务商文档里的模型 ID，例如 deepseek-chat。</span>
        </div>
      </div>

      <div class="settings-group">
        <div class="settings-group-head">
          <span class="settings-group-title">认证</span>
          <span class="status-badge" :class="{ on: state.aiConfig.has_key }">
            {{ state.aiConfig.has_key ? '已配置' : '未配置' }}
          </span>
        </div>
        <div class="settings-field">
          <label for="ai-key">API Key</label>
          <input
            id="ai-key"
            v-model="apiKey"
            type="password"
            autocomplete="off"
            placeholder="留空则保持不变"
          />
          <span class="field-hint">Key 存在 Windows 凭据管理器，不写进数据库。</span>
        </div>
        <div v-if="state.aiConfig.has_key" class="settings-field-actions">
          <button class="settings-btn danger" :disabled="saving" @click="clearKey">
            <Icon name="trash" :size="13" /> 清除已保存的 Key
          </button>
        </div>
      </div>

      <div class="settings-group">
        <span class="settings-group-title">本地数据</span>
        <div class="settings-row">
          <span class="field-hint">笔记保存在本机 SQLite 文件；备份就是复制这个目录。</span>
          <button class="settings-btn" @click="openDataDir">
            <Icon name="folder" :size="13" /> 打开数据目录
          </button>
        </div>
      </div>

      <p v-if="error" class="settings-error">{{ error }}</p>

      <div class="modal-actions settings-actions">
        <button class="ghost" @click="emit('close')">取消</button>
        <button class="primary" :disabled="saving" @click="save">
          <Icon name="check" :size="14" /> 保存
        </button>
      </div>
    </div>
  </div>
</template>
