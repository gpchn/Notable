<script setup>
import { computed, onBeforeUnmount, onMounted, ref } from 'vue'
import { listen } from '@tauri-apps/api/event'
import { state, refreshTree } from '../store.js'
import * as api from '../lib/api.js'
import Icon from './Icon.vue'

const baseUrl = ref('')
const model = ref('')
const apiKey = ref('')
const autoSave = ref(state.autoSave)
const exaEnabled = ref(false)
const exaKey = ref('')
const searchConfig = ref({ exa_enabled: false, exa_has_key: false })
const dataLocation = ref('app')
const dataInfo = ref({ location: 'app', path: '', app_dir: '', install_dir: '' })
const saving = ref(false)
const error = ref('')
const notice = ref('')
const exporting = ref(false)
const exportProgress = ref({ done: 0, total: 0 })
const exportResult = ref(null)
let noticeTimer = null
let unlistenExport = null
const exportIndeterminate = computed(() => exportProgress.value.total <= 0)
const exportPercent = computed(() => {
  const { done, total } = exportProgress.value
  if (total <= 0) return 0
  return Math.min(100, Math.round((done / total) * 100))
})

function clearNoticeTimer() {
  if (noticeTimer != null) {
    clearTimeout(noticeTimer)
    noticeTimer = null
  }
}

function showNotice(text) {
  notice.value = text
  clearNoticeTimer()
  noticeTimer = setTimeout(() => {
    notice.value = ''
    noticeTimer = null
  }, 2400)
}

function dialogPath(value) {
  if (Array.isArray(value)) value = value[0]
  if (typeof value === 'string') return value
  return value?.path || null
}

function dialogPaths(value) {
  if (!value) return []
  const list = Array.isArray(value) ? value : [value]
  return list
    .map((item) => (typeof item === 'string' ? item : item?.path || null))
    .filter(Boolean)
}

onMounted(async () => {
  try {
    unlistenExport = await listen('export-progress', (event) => {
      const payload = event?.payload || {}
      exportProgress.value = {
        done: Number(payload.done) || 0,
        total: Number(payload.total) || 0
      }
    })
  } catch {}
  try {
    state.aiConfig = await api.getAiConfig()
    baseUrl.value = state.aiConfig.base_url
    model.value = state.aiConfig.model
  } catch (e) {
    error.value = String(e)
  }
  try {
    const cfg = await api.getSearchConfig()
    searchConfig.value = cfg
    exaEnabled.value = Boolean(cfg.exa_enabled)
  } catch (e) {
    if (!error.value) error.value = String(e)
  }
  try {
    const info = await api.getDataLocation()
    dataInfo.value = info
    dataLocation.value = info.location === 'install' ? 'install' : 'app'
  } catch (e) {
    if (!error.value) error.value = String(e)
  }
})

onBeforeUnmount(() => {
  clearNoticeTimer()
  unlistenExport?.()
  unlistenExport = null
})

async function run(fn) {
  saving.value = true
  error.value = ''
  notice.value = ''
  clearNoticeTimer()
  try {
    await fn()
    return true
  } catch (e) {
    error.value = String(e)
    return false
  } finally {
    saving.value = false
  }
}

async function save() {
  error.value = ''
  notice.value = ''
  if (!baseUrl.value.trim() || !model.value.trim()) {
    error.value = '接口地址和模型不能为空'
    return
  }
  await run(async () => {
    const targetLocation = dataLocation.value === 'install' ? 'install' : 'app'
    if (targetLocation !== dataInfo.value.location) {
      const info = await api.setDataLocation(targetLocation)
      dataInfo.value = info
    }
    await api.saveAiConfig(baseUrl.value.trim(), model.value.trim())
    if (apiKey.value.trim()) await api.saveApiKey(apiKey.value.trim())
    apiKey.value = ''
    await api.saveSearchConfig(exaEnabled.value)
    if (exaKey.value.trim()) await api.saveExaApiKey(exaKey.value.trim())
    exaKey.value = ''
    searchConfig.value = await api.getSearchConfig()
    state.aiConfig = await api.getAiConfig()
    state.autoSave = autoSave.value
    showNotice('已保存')
  })
}

const clearKey = () =>
  run(async () => {
    await api.saveApiKey('')
    apiKey.value = ''
    state.aiConfig = await api.getAiConfig()
    showNotice('已清除')
  })

const clearExaKey = () =>
  run(async () => {
    await api.saveExaApiKey('')
    exaKey.value = ''
    searchConfig.value = await api.getSearchConfig()
    showNotice('已清除')
  })

async function exportAllData() {
  error.value = ''
  exportResult.value = null
  try {
    const destination = dialogPath(
      await api.pickOpenPath({
        title: '选择 Markdown 导出目录',
        directory: true,
        multiple: false
      })
    )
    if (!destination) return
    await run(async () => {
      exporting.value = true
      exportProgress.value = { done: 0, total: 0 }
      try {
        const result = await api.exportMarkdown(destination)
        exportResult.value = result
        showNotice(
          `已导出 ${result?.tree_count ?? 0} 篇笔记、${result?.board_count ?? 0} 张看板卡片`
        )
      } finally {
        exporting.value = false
      }
    })
  } catch (e) {
    exporting.value = false
    error.value = String(e)
  }
}

async function importAllData() {
  error.value = ''
  try {
    const paths = dialogPaths(
      await api.pickOpenPath({
        title: '选择要导入的 Markdown 文件',
        multiple: true,
        directory: false,
        filters: [{ name: 'Markdown', extensions: ['md', 'markdown'] }]
      })
    )
    if (!paths.length) return
    await run(async () => {
      const count = await api.importMarkdown(paths)
      await refreshTree()
      showNotice(`已导入 ${count} 篇笔记`)
    })
  } catch (e) {
    error.value = String(e)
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
  <div class="settings-view">
    <div class="view-head" data-tauri-drag-region>
      <span class="view-title">设置</span>
    </div>
    <div class="settings-scroll">
      <div class="settings-page">
        <div class="settings-group">
          <span class="settings-group-title">连接</span>
          <div class="settings-grid-2">
            <div class="settings-field">
              <label for="ai-base">接口地址</label>
              <input id="ai-base" v-model="baseUrl" placeholder="https://api.deepseek.com/v1" />
              <span class="field-hint">填到 /v1 即可</span>
            </div>
            <div class="settings-field">
              <label for="ai-model">模型</label>
              <input id="ai-model" v-model="model" placeholder="deepseek-chat" />
            </div>
          </div>
        </div>

        <div class="settings-group">
          <div class="settings-group-head">
            <span class="settings-group-title">认证</span>
            <span class="status-badge" :class="{ on: state.aiConfig.has_key }">{{
              state.aiConfig.has_key ? '已配置' : '未配置'
            }}</span>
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
            <span class="field-hint">保存在 Windows 凭据管理器</span>
          </div>
          <div v-if="state.aiConfig.has_key" class="settings-field-actions">
            <button class="settings-btn danger" :disabled="saving" @click="clearKey">
              <Icon name="trash" :size="13" /> 清除已保存的 Key
            </button>
          </div>
        </div>

        <div class="settings-group">
          <div class="settings-group-head">
            <span class="settings-group-title">联网搜索</span>
            <span class="status-badge" :class="{ on: exaEnabled }">{{
              exaEnabled ? 'Exa' : 'Bing'
            }}</span>
          </div>
          <label class="settings-check">
            <input
              v-model="exaEnabled"
              type="checkbox"
              class="settings-check-input"
              :disabled="saving"
            />
            <span class="settings-check-box" aria-hidden="true">
              <Icon v-if="exaEnabled" name="check" :size="12" />
            </span>
            <span>使用 Exa 搜索（可选）</span>
          </label>
          <span class="field-hint">开启后优先使用 Exa，失败回退 Bing</span>
          <div class="settings-field">
            <label for="exa-key">Exa API Key</label>
            <input
              id="exa-key"
              v-model="exaKey"
              type="password"
              autocomplete="off"
              placeholder="留空则保持不变"
            />
          </div>
          <div v-if="searchConfig.exa_has_key" class="settings-field-actions">
            <button class="settings-btn danger" :disabled="saving" @click="clearExaKey">
              <Icon name="trash" :size="13" /> 清除已保存的 Exa Key
            </button>
          </div>
        </div>

        <div class="settings-group">
          <span class="settings-group-title">编辑</span>
          <label class="settings-check">
            <input
              v-model="autoSave"
              type="checkbox"
              class="settings-check-input"
              :disabled="saving"
            />
            <span class="settings-check-box" aria-hidden="true">
              <Icon v-if="autoSave" name="check" :size="12" />
            </span>
            <span>自动保存</span>
          </label>
          <span class="field-hint">停止输入约 1 秒自动保存</span>
        </div>

        <div class="settings-group">
          <span class="settings-group-title">导入导出</span>
          <div class="settings-row">
            <span class="settings-row-buttons">
              <button class="settings-btn" :disabled="saving" @click="exportAllData">
                <Icon name="save" :size="13" /> {{ exporting ? '导出中…' : '导出 Markdown' }}
              </button>
              <button class="settings-btn" :disabled="saving" @click="importAllData">
                <Icon name="folder" :size="13" /> 导入 Markdown
              </button>
            </span>
          </div>
          <div v-if="exporting" class="export-status">
            <div class="export-progress-track">
              <div
                class="export-progress-fill"
                :class="{ indeterminate: exportIndeterminate }"
                :style="exportIndeterminate ? null : { width: exportPercent + '%' }"
              ></div>
            </div>
            <span>{{
              exportProgress.total
                ? `正在导出 ${exportProgress.done}/${exportProgress.total} 篇…`
                : '正在准备导出…'
            }}</span>
          </div>
          <div v-else-if="exportResult" class="export-status done">
            <span class="export-done-title">
              <Icon name="check" :size="14" /> 已导出 {{ exportResult.tree_count ?? 0 }} 篇笔记、{{
                exportResult.board_count ?? 0
              }}
              张看板卡片
            </span>
            <small v-if="exportResult.directory">{{ exportResult.directory }}</small>
          </div>
        </div>

        <div class="settings-group">
          <span class="settings-group-title">本地数据</span>
          <div class="settings-field">
            <span class="settings-field-label">存储位置</span>
            <div class="settings-radio-grid">
              <label class="settings-radio">
                <input
                  v-model="dataLocation"
                  type="radio"
                  name="data-location"
                  value="app"
                  :disabled="saving"
                />
                <span class="settings-radio-text">
                  <strong>应用数据目录（默认）</strong>
                  <small>{{ dataInfo.app_dir || '加载中…' }}</small>
                </span>
              </label>
              <label class="settings-radio">
                <input
                  v-model="dataLocation"
                  type="radio"
                  name="data-location"
                  value="install"
                  :disabled="saving"
                />
                <span class="settings-radio-text">
                  <strong>安装目录</strong>
                  <small>{{ dataInfo.install_dir || '加载中…' }}</small>
                </span>
              </label>
            </div>
            <span class="field-hint">切换时自动迁移数据库</span>
          </div>
          <div class="settings-row">
            <button class="settings-btn" :disabled="saving" @click="openDataDir">
              <Icon name="folder" :size="13" /> 打开数据目录
            </button>
          </div>
        </div>

        <p v-if="error" class="settings-error">{{ error }}</p>
        <div class="settings-actions">
          <span v-if="notice" class="settings-saved">{{ notice }}</span>
          <button class="primary" :disabled="saving" @click="save">
            <Icon name="check" :size="14" /> {{ saving ? '保存中…' : '保存设置' }}
          </button>
        </div>
      </div>
    </div>
  </div>
</template>
