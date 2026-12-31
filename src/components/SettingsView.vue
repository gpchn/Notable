<script setup>
import { computed, onBeforeUnmount, onMounted, ref } from 'vue'
import { listen } from '@tauri-apps/api/event'
import { state, refreshTree, refreshBoards, reloadCurrentNote } from '../store.js'
import * as api from '../lib/api.js'
import { confirmDialog } from '../dialog.js'
import { AI_PROVIDERS, findProvider, providerRequiresKey } from '../lib/aiProviders.js'
import Icon from './Icon.vue'

const provider = ref('deepseek')
const baseUrl = ref('')
const model = ref('')
const apiKey = ref('')
const currentProvider = computed(() => findProvider(provider.value))
const keyRequired = computed(() => providerRequiresKey(provider.value))
const aiStatusLabel = computed(() => {
  if (!keyRequired.value) return state.aiConfig.has_key ? '已配置' : '无需 Key'
  return state.aiConfig.provider === provider.value && state.aiConfig.has_key
    ? '已配置'
    : '未配置'
})
const apiProtocolHint = computed(() => {
  if (provider.value === 'anthropic') return '使用 Anthropic Messages 原生协议。'
  if (provider.value === 'gemini') return '使用 Gemini generateContent 原生协议。'
  return '使用 OpenAI 兼容的 /chat/completions 协议。'
})
const autoSave = ref(state.autoSave)
const autoSaveDelay = ref(Math.round(state.autoSaveDelay / 1000))
const exaEnabled = ref(false)
const exaKey = ref('')
const searchConfig = ref({ exa_enabled: false, exa_has_key: false })
const dataLocation = ref('app')
const dataInfo = ref({ location: 'app', path: '', app_dir: '', install_dir: '' })
const saving = ref(false)
const error = ref('')
const notice = ref('')
const exporting = ref(false)
const exportExcludePrivate = ref(false)
const exportProgress = ref({ done: 0, total: 0 })
const exportResult = ref(null)
const importSource = ref('')
const importPreview = ref(null)
const importResolutions = ref({})
const importResult = ref(null)
const importing = ref(false)
const mcpConfig = ref({ enabled: false, port: 0, token: '', http_url: '', stdio_config: '' })
const mcpEnabled = ref(false)
const mcpBusy = ref(false)
let noticeTimer = null
let unlistenExport = null
const exportIndeterminate = computed(() => exportProgress.value.total <= 0)
const exportPercent = computed(() => {
  const { done, total } = exportProgress.value
  if (total <= 0) return 0
  return Math.min(100, Math.round((done / total) * 100))
})

const NOTE_CONFLICT_OPTIONS = [
  { value: 'db', label: '保留数据库' },
  { value: 'file', label: '采用文件' },
  { value: 'both', label: '两者都留' }
]
const BOARD_CONFLICT_OPTIONS = [
  { value: 'db', label: '保留数据库' },
  { value: 'package', label: '采用导出包结构' }
]
const NOTE_ACTION_LABELS = {
  new: '新建',
  update: '从文件更新',
  keep_db: '保留数据库',
  missing: '文件缺失',
  conflict: '冲突',
  unchanged: '未变化'
}
const BOARD_ACTION_LABELS = { create: '新建看板', conflict: '冲突', unchanged: '未变化' }
const noteActionLabel = (action) => NOTE_ACTION_LABELS[action] || action
const boardActionLabel = (action) => BOARD_ACTION_LABELS[action] || action

const importSourceName = computed(() => {
  const parts = String(importSource.value || '')
    .split(/[\\/]/)
    .filter(Boolean)
  return parts[parts.length - 1] || importSource.value
})
const importConflictNotes = computed(() =>
  (importPreview.value?.notes || []).filter((n) => n.action === 'conflict')
)
const importConflictBoards = computed(() =>
  (importPreview.value?.boards || []).filter((b) => b.action === 'conflict')
)
const importConflictCount = computed(
  () => importConflictNotes.value.length + importConflictBoards.value.length
)
const importStats = computed(() => {
  const summary = importPreview.value?.summary
  if (!summary) return []
  const items = []
  const add = (label, value, tone = 'neutral') => {
    if (value) items.push({ label, value, tone })
  }
  add('新建', summary.new_notes, 'ok')
  add('更新', summary.updated_notes, 'ok')
  add('冲突', importConflictCount.value, 'warn')
  add('缺失', summary.missing_files, 'warn')
  add('保留数据库', summary.kept_db)
  add('新看板', summary.new_boards, 'ok')
  add('外部文件', summary.external_files, 'ok')
  if (summary.unchanged || !items.length) add('未变化', summary.unchanged)
  return items
})
const importDetailNotes = computed(() =>
  (importPreview.value?.notes || []).filter(
    (n) => !['conflict', 'unchanged'].includes(n.action)
  )
)
const importDetailBoards = computed(() =>
  (importPreview.value?.boards || []).filter(
    (b) => !['conflict', 'unchanged'].includes(b.action)
  )
)
const importDetailCount = computed(
  () =>
    importDetailNotes.value.length +
    importDetailBoards.value.length +
    (importPreview.value?.new_files?.length || 0)
)
const importResultSummary = computed(() => {
  const result = importResult.value
  if (!result) return ''
  const parts = []
  if (result.created_notes) parts.push(`新建 ${result.created_notes} 篇`)
  if (result.updated_notes) parts.push(`更新 ${result.updated_notes} 篇`)
  if (result.copied_notes) parts.push(`复制 ${result.copied_notes} 篇`)
  if (result.created_boards) parts.push(`新建看板 ${result.created_boards} 个`)
  if (result.updated_boards) parts.push(`更新看板 ${result.updated_boards} 个`)
  return parts.length ? `导入完成：${parts.join('、')}` : '导入完成：没有变化'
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
    provider.value = findProvider(state.aiConfig.provider).id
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
  await loadMcpConfig()
})

async function loadMcpConfig() {
  try {
    const cfg = await api.getMcpConfig()
    mcpConfig.value = cfg
    mcpEnabled.value = Boolean(cfg.enabled)
  } catch (e) {
    if (!error.value) error.value = String(e)
  }
}

async function toggleMcp(e) {
  const next = Boolean(e.target.checked)
  mcpBusy.value = true
  error.value = ''
  try {
    const cfg = await api.setMcpEnabled(next)
    mcpConfig.value = cfg
    mcpEnabled.value = Boolean(cfg.enabled)
    showNotice(next ? 'MCP 已启用' : 'MCP 已关闭')
  } catch (err) {
    error.value = String(err)
    mcpEnabled.value = !next
    e.target.checked = mcpEnabled.value
  } finally {
    mcpBusy.value = false
  }
}

async function copyMcpConfig() {
  try {
    await navigator.clipboard.writeText(mcpConfig.value.stdio_config || '')
    showNotice('已复制 MCP 配置')
  } catch (e) {
    error.value = String(e)
  }
}

async function copyMcpToken() {
  try {
    await navigator.clipboard.writeText(mcpConfig.value.token || '')
    showNotice('已复制 HTTP Token')
  } catch (e) {
    error.value = String(e)
  }
}

async function regenerateMcpTokenConfirm() {
  const ok = await confirmDialog({
    title: '重新生成 MCP Token',
    message: '旧 Token 会立即失效，使用 HTTP 直连的客户端需要更新配置；stdio 桥会自动读取新 Token。',
    confirmText: '重新生成',
    danger: true
  })
  if (!ok) return
  mcpBusy.value = true
  error.value = ''
  try {
    const cfg = await api.regenerateMcpToken()
    mcpConfig.value = cfg
    showNotice('已重新生成 Token')
  } catch (e) {
    error.value = String(e)
  } finally {
    mcpBusy.value = false
  }
}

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
    await api.saveAiConfig(provider.value, baseUrl.value.trim(), model.value.trim())
    if (apiKey.value.trim()) await api.saveApiKey(provider.value, apiKey.value.trim())
    apiKey.value = ''
    await api.saveSearchConfig(exaEnabled.value)
    if (exaKey.value.trim()) await api.saveExaApiKey(exaKey.value.trim())
    exaKey.value = ''
    searchConfig.value = await api.getSearchConfig()
    state.aiConfig = await api.getAiConfig()
    state.autoSave = autoSave.value
    state.autoSaveDelay = Number(autoSaveDelay.value) * 1000
    showNotice('已保存')
  })
}

const clearKey = () =>
  run(async () => {
    await api.saveApiKey(provider.value, '')
    apiKey.value = ''
    state.aiConfig = await api.getAiConfig()
    showNotice('已清除')
  })

function onProviderChange(e) {
  const next = findProvider(e.target.value)
  provider.value = next.id
  apiKey.value = ''
  if (next.id !== 'custom') {
    baseUrl.value = next.base
    model.value = next.model
  }
}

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
        title: '选择数据包导出目录',
        directory: true,
        multiple: false
      })
    )
    if (!destination) return
    await run(async () => {
      exporting.value = true
      exportProgress.value = { done: 0, total: 0 }
      try {
        const result = await api.exportMarkdown(destination, exportExcludePrivate.value)
        exportResult.value = result
        showNotice(`已导出 ${result?.count ?? 0} 篇笔记`)
      } finally {
        exporting.value = false
      }
    })
  } catch (e) {
    exporting.value = false
    error.value = String(e)
  }
}

async function chooseImportPackage() {
  error.value = ''
  importResult.value = null
  importPreview.value = null
  try {
    const source = dialogPath(
      await api.pickOpenPath({
        title: '选择导出包目录（含 notable-export.json）',
        directory: true,
        multiple: false
      })
    )
    if (!source) return
    await run(async () => {
      const preview = await api.previewImportPackage(source)
      const resolutions = {}
      for (const note of preview.notes || []) {
        if (note.action === 'conflict') resolutions[note.uid] = 'db'
      }
      for (const board of preview.boards || []) {
        if (board.action === 'conflict') resolutions[board.uid] = 'db'
      }
      importSource.value = source
      importPreview.value = preview
      importResolutions.value = resolutions
    })
  } catch (e) {
    error.value = String(e)
  }
}

function cancelImportPreview() {
  importPreview.value = null
  importSource.value = ''
  importResolutions.value = {}
}

async function applyImportPackage() {
  if (!importPreview.value || importing.value) return
  error.value = ''
  await run(async () => {
    importing.value = true
    try {
      const result = await api.applyImportPackage(importSource.value, importResolutions.value)
      importResult.value = result
      cancelImportPreview()
      await refreshTree()
      await refreshBoards()
      await reloadCurrentNote()
      showNotice(
        `导入完成：新建 ${result.created_notes} 篇、更新 ${result.updated_notes} 篇`
      )
    } finally {
      importing.value = false
    }
  })
}

async function importAllData() {
  error.value = ''
  try {
    const paths = dialogPaths(
      await api.pickOpenPath({
        title: '选择要导入的外部 Markdown 文件',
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
          <div class="settings-group-head">
            <span class="settings-group-title">AI 接口</span>
            <span
              class="status-badge"
              :class="{ on: state.aiConfig.has_key || !keyRequired }"
              >{{ aiStatusLabel }}</span
            >
          </div>
          <div class="settings-grid-2">
            <div class="settings-field">
              <label for="ai-provider">接口提供商</label>
              <select
                id="ai-provider"
                :value="provider"
                :disabled="saving"
                @change="onProviderChange"
              >
                <option v-for="p in AI_PROVIDERS" :key="p.id" :value="p.id">
                  {{ p.name }}
                </option>
              </select>
            </div>
            <div class="settings-field">
              <label for="ai-model">模型</label>
              <input
                id="ai-model"
                v-model="model"
                autocomplete="off"
                :placeholder="currentProvider.model || '模型名称'"
              />
            </div>
          </div>
          <div class="settings-field">
            <label for="ai-base">接口地址</label>
            <input
              id="ai-base"
              v-model="baseUrl"
              autocomplete="off"
              :placeholder="currentProvider.base || 'https://example.com/v1'"
            />
            <span class="field-hint">{{ apiProtocolHint }}</span>
          </div>
          <div class="settings-field">
            <label for="ai-key">API Key</label>
            <input
              id="ai-key"
              v-model="apiKey"
              type="password"
              autocomplete="off"
              :placeholder="keyRequired ? '留空则保持不变' : '本地 / 自定义服务可留空'"
            />
            <span class="field-hint"
              >Key 按厂商分别保存在 Windows 凭据管理器，不写入数据库或导出包。</span
            >
          </div>
          <div
            v-if="state.aiConfig.provider === provider && state.aiConfig.has_key"
            class="settings-field-actions"
          >
            <button class="settings-btn danger" :disabled="saving" @click="clearKey">
              <Icon name="trash" :size="13" /> 清除已保存的 Key
            </button>
          </div>
        </div>

        <div class="settings-group">
          <span class="settings-group-title">联网搜索</span>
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
          <div class="settings-field">
            <label for="auto-save-delay">等待间隔</label>
            <select id="auto-save-delay" v-model.number="autoSaveDelay" :disabled="saving || !autoSave">
              <option :value="1">1 秒</option>
              <option :value="2">2 秒</option>
              <option :value="3">3 秒</option>
              <option :value="5">5 秒</option>
              <option :value="10">10 秒</option>
            </select>
          </div>
        </div>

        <div class="settings-group">
          <span class="settings-group-title">导入导出</span>
          <div class="settings-row">
            <span class="settings-row-buttons">
              <button class="settings-btn" :disabled="saving" @click="exportAllData">
                <Icon name="save" :size="13" /> {{ exporting ? '导出中…' : '导出数据包' }}
              </button>
              <button class="settings-btn" :disabled="saving" @click="chooseImportPackage">
                <Icon name="folder" :size="13" /> 导入数据包
              </button>
              <button class="settings-btn" :disabled="saving" @click="importAllData">
                <Icon name="folder" :size="13" /> 导入外部 .md
              </button>
            </span>
          </div>
          <label class="settings-check">
            <input
              v-model="exportExcludePrivate"
              type="checkbox"
              class="settings-check-input"
              :disabled="saving || exporting"
            />
            <span class="settings-check-box" aria-hidden="true">
              <Icon v-if="exportExcludePrivate" name="check" :size="12" />
            </span>
            <span>导出时排除私密区</span>
          </label>
          <div v-if="importPreview" class="import-preview">
            <div class="import-preview-head">
              <div class="import-preview-heading">
                <strong>导入预览</strong>
                <span v-if="importSourceName" class="import-source" :title="importSource">{{
                  importSourceName
                }}</span>
              </div>
              <div class="import-summary">
                <span
                  v-for="item in importStats"
                  :key="item.label"
                  class="import-stat"
                  :class="item.tone"
                >
                  <strong>{{ item.value }}</strong
                  ><span>{{ item.label }}</span>
                </span>
              </div>
            </div>
            <div v-if="importPreview.warnings?.length" class="import-warnings">
              <span v-for="(w, i) in importPreview.warnings" :key="i">{{ w }}</span>
            </div>
            <div v-if="importConflictCount" class="import-conflicts">
              <div class="import-section-title">
                需要确认 <span class="import-count">{{ importConflictCount }}</span>
              </div>
              <div
                v-for="note in importConflictNotes"
                :key="note.uid"
                class="import-conflict-row"
              >
                <div class="import-conflict-info">
                  <strong>{{ note.title || '未命名笔记' }}</strong>
                  <small v-if="note.path">{{ note.path }}</small>
                </div>
                <div class="import-choice-group" role="group" aria-label="冲突处理方式">
                  <button
                    v-for="option in NOTE_CONFLICT_OPTIONS"
                    :key="option.value"
                    type="button"
                    :class="{ active: importResolutions[note.uid] === option.value }"
                    @click="importResolutions[note.uid] = option.value"
                  >
                    {{ option.label }}
                  </button>
                </div>
              </div>
              <div
                v-for="board in importConflictBoards"
                :key="board.uid"
                class="import-conflict-row"
              >
                <div class="import-conflict-info">
                  <strong>{{ board.name }}</strong>
                  <small>看板结构</small>
                </div>
                <div class="import-choice-group" role="group" aria-label="看板冲突处理方式">
                  <button
                    v-for="option in BOARD_CONFLICT_OPTIONS"
                    :key="option.value"
                    type="button"
                    :class="{ active: importResolutions[board.uid] === option.value }"
                    @click="importResolutions[board.uid] = option.value"
                  >
                    {{ option.label }}
                  </button>
                </div>
              </div>
            </div>
            <details v-if="importDetailCount" class="import-details">
              <summary>
                查看其余变化 <span>{{ importDetailCount }}</span>
              </summary>
              <div class="import-detail-list">
                <div
                  v-for="note in importDetailNotes"
                  :key="note.uid"
                  class="import-change-row"
                >
                  <span class="import-change-title">{{ note.title || '未命名笔记' }}</span>
                  <span class="import-change-meta">
                    <span class="import-action-tag">{{ noteActionLabel(note.action) }}</span>
                    <small>{{ note.path }}</small>
                  </span>
                </div>
                <div
                  v-for="file in importPreview.new_files"
                  :key="file"
                  class="import-change-row"
                >
                  <span class="import-change-title">{{ file }}</span>
                  <span class="import-change-meta">
                    <span class="import-action-tag">外部文件</span>
                  </span>
                </div>
                <div
                  v-for="board in importDetailBoards"
                  :key="'b-' + board.uid"
                  class="import-change-row"
                >
                  <span class="import-change-title">{{ board.name }}</span>
                  <span class="import-change-meta">
                    <span class="import-action-tag">{{ boardActionLabel(board.action) }}</span>
                    <small>看板</small>
                  </span>
                </div>
              </div>
            </details>
            <div class="import-preview-actions">
              <button class="settings-btn" :disabled="importing" @click="cancelImportPreview">
                取消
              </button>
              <button class="settings-btn primary" :disabled="importing" @click="applyImportPackage">
                {{ importing ? '导入中…' : '确认导入' }}
              </button>
            </div>
          </div>
          <div v-if="importResult" class="export-status done">
            <span class="export-done-title">
              <Icon name="check" :size="14" /> {{ importResultSummary }}
            </span>
            <span v-if="importResult.unresolved_links" class="export-note">
              {{ importResult.unresolved_links }} 个 wikilink 未能解析，已原样保留
            </span>
            <span v-for="(w, i) in importResult.warnings" :key="i" class="export-note warn">{{
              w
            }}</span>
          </div>
          <div v-if="exporting" class="export-status">
            <div class="export-progress-track">
              <div
                class="export-progress-fill"
                :class="{ indeterminate: exportIndeterminate }"
                :style="exportIndeterminate ? null : { width: exportPercent + '%' }"
              ></div>
            </div>
            <span v-if="exportProgress.total"
              >正在导出 {{ exportProgress.done }}/{{ exportProgress.total }} 篇（{{
                exportPercent
              }}%）</span
            >
            <span v-else>正在准备导出…</span>
          </div>
          <div v-else-if="exportResult" class="export-status done">
            <span class="export-done-title">
              <Icon name="check" :size="14" /> 已导出 {{ exportResult.count ?? 0 }} 篇笔记<template
                v-if="exportResult.board_count"
              >
                · {{ exportResult.board_count }} 张看板卡片</template
              >
            </span>
            <span v-if="exportResult.directory" class="export-path">{{
              exportResult.directory
            }}</span>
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
          </div>
          <div class="settings-row">
            <button class="settings-btn" :disabled="saving" @click="openDataDir">
              <Icon name="folder" :size="13" /> 打开数据目录
            </button>
          </div>
        </div>

        <div class="settings-group">
          <div class="settings-group-head">
            <span class="settings-group-title">外部连接（MCP）</span>
            <span class="status-badge" :class="{ on: mcpEnabled }">{{
              mcpEnabled ? '已启用' : '未启用'
            }}</span>
          </div>
          <label class="settings-check">
            <input
              type="checkbox"
              class="settings-check-input"
              :checked="mcpEnabled"
              :disabled="mcpBusy"
              @change="toggleMcp"
            />
            <span class="settings-check-box" aria-hidden="true">
              <Icon v-if="mcpEnabled" name="check" :size="12" />
            </span>
            <span>启用 MCP 服务器</span>
          </label>
          <template v-if="mcpEnabled">
            <div class="settings-field">
              <label for="mcp-config">stdio 客户端配置</label>
              <textarea
                id="mcp-config"
                class="mcp-config-text"
                readonly
                rows="6"
                :value="mcpConfig.stdio_config"
              ></textarea>
            </div>
            <div v-if="mcpConfig.http_url" class="settings-field">
              <label for="mcp-http-url">HTTP 端点</label>
              <input id="mcp-http-url" readonly :value="mcpConfig.http_url" />
            </div>
            <div class="settings-row">
              <span class="settings-row-buttons">
                <button class="settings-btn" :disabled="mcpBusy" @click="copyMcpConfig">
                  <Icon name="save" :size="13" /> 复制配置
                </button>
                <button class="settings-btn" :disabled="mcpBusy" @click="copyMcpToken">
                  <Icon name="link" :size="13" /> 复制 HTTP Token
                </button>
                <button
                  class="settings-btn danger"
                  :disabled="mcpBusy"
                  @click="regenerateMcpTokenConfirm"
                >
                  <Icon name="restore" :size="13" /> 重新生成 Token
                </button>
              </span>
            </div>
          </template>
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
