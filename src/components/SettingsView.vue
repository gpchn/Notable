<script setup>
import { computed, onBeforeUnmount, onMounted, reactive, ref, watch } from 'vue'
import { listen } from '@tauri-apps/api/event'
import {
  state,
  refreshTree,
  refreshBoards,
  reloadCurrentNote,
  refreshCloudSync,
  runCloudBackup
} from '../store.js'
import * as api from '../lib/api.js'
import { confirmDialog, promptDialog } from '../dialog.js'
import { AI_PROVIDERS, findProvider, providerRequiresKey } from '../lib/aiProviders.js'
import { QUOTA_PROVIDERS, buildQuotaView } from '../lib/quota.js'
import { SEARCH_PROVIDERS, findSearchProvider } from '../lib/searchProviders.js'
import Icon from './Icon.vue'

const emit = defineEmits(['open-guide'])
const provider = ref('notable')
const baseUrl = ref('')
const model = ref('')
const apiKey = ref('')
const currentProvider = computed(() => findProvider(provider.value))
const keyRequired = computed(() => providerRequiresKey(provider.value))
const hasSavedKey = computed(
  () => state.aiConfig.provider === provider.value && state.aiConfig.has_key
)
const aiStatusLabel = computed(() => {
  if (provider.value === 'notable') return hasSavedKey.value ? '已登录' : '未登录'
  if (!keyRequired.value) return '无需 Key'
  return hasSavedKey.value ? '已配置' : '未配置'
})
const autoSave = ref(state.autoSave)
const autoSaveDelay = ref(Math.round(state.autoSaveDelay / 1000))
const searchProvider = ref('bing')
const searchBaseUrl = ref('')
const searchKey = ref('')
const searchConfig = ref({
  provider: 'bing',
  base_url: '',
  has_key: false,
  key_required: false
})
const currentSearchProvider = computed(() => findSearchProvider(searchProvider.value))
const searchHasSavedKey = computed(
  () =>
    searchConfig.value.provider === searchProvider.value &&
    Boolean(searchConfig.value.has_key)
)
const dataLocation = ref('app')
const dataInfo = ref({ location: 'app', path: '', app_dir: '', install_dir: '' })
const copyingRecoveryKey = ref(false)
const initial = reactive({
  aiProvider: provider.value,
  aiBaseUrl: baseUrl.value,
  aiModel: model.value,
  searchProvider: searchProvider.value,
  searchBaseUrl: searchBaseUrl.value,
  autoSave: autoSave.value,
  autoSaveDelay: Number(autoSaveDelay.value),
  dataLocation: dataLocation.value
})
const aiProviderModified = computed(() => provider.value !== initial.aiProvider)
const aiBaseModified = computed(() => baseUrl.value.trim() !== initial.aiBaseUrl.trim())
const aiModelModified = computed(() => model.value.trim() !== initial.aiModel.trim())
const aiKeyModified = computed(() => Boolean(apiKey.value.trim()))
const searchProviderModified = computed(() => searchProvider.value !== initial.searchProvider)
const searchBaseModified = computed(
  () => searchBaseUrl.value.trim() !== initial.searchBaseUrl.trim()
)
const searchKeyModified = computed(() => Boolean(searchKey.value.trim()))
const autoSaveModified = computed(() => autoSave.value !== initial.autoSave)
const autoSaveDelayModified = computed(
  () => Number(autoSaveDelay.value) !== Number(initial.autoSaveDelay)
)
const dataLocationModified = computed(() => dataLocation.value !== initial.dataLocation)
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
const mcpConfig = ref({ enabled: false, write_enabled: false, port: 0, token: '', http_url: '', stdio_config: '' })
const mcpEnabled = ref(false)
const mcpWriteEnabled = ref(false)
const mcpBusy = ref(false)
const cloud = ref({ server_url: '', email: '', logged_in: false, last_backup_at: 0 })
const cloudServerUrl = ref('')
const cloudEmail = ref('')
const cloudPassword = ref('')
const cloudSnapshots = ref([])
const cloudError = ref('')
const cloudBusy = ref(false)
let cloudSnapshotSeq = 0
let pendingVerification = null
const QUOTA_CACHE_KEY = 'notable.aiQuotaCache'
function readQuotaCache() {
  try {
    const raw = JSON.parse(localStorage.getItem(QUOTA_CACHE_KEY) || '{}')
    return raw && typeof raw === 'object' ? raw : {}
  } catch {
    return {}
  }
}
function cachedQuotaFor(target) {
  const cached = readQuotaCache()[target]
  return cached && cached.provider === target ? cached : null
}
function rememberQuota(target, value) {
  try {
    const cache = readQuotaCache()
    cache[target] = value
    localStorage.setItem(QUOTA_CACHE_KEY, JSON.stringify(cache))
  } catch {}
}
function forgetQuota(target) {
  try {
    if (!target) {
      localStorage.removeItem(QUOTA_CACHE_KEY)
      return
    }
    const cache = readQuotaCache()
    delete cache[target]
    localStorage.setItem(QUOTA_CACHE_KEY, JSON.stringify(cache))
  } catch {}
}

const quota = ref(cachedQuotaFor(provider.value))
const quotaLoading = ref(false)
const quotaError = ref('')
const quotaSupported = computed(() => QUOTA_PROVIDERS.includes(provider.value))
const quotaView = computed(() => buildQuotaView(quota.value))
let quotaSeq = 0

async function loadQuota(force = false, silent = false) {
  const target = provider.value
  if (!QUOTA_PROVIDERS.includes(target)) {
    quotaSeq++
    quota.value = null
    quotaError.value = ''
    quotaLoading.value = false
    return
  }
  const seq = ++quotaSeq
  if (quota.value && quota.value.provider !== target) {
    quota.value = cachedQuotaFor(target)
  }
  if (!silent) quotaLoading.value = true
  quotaError.value = ''
  try {
    const res = await api.getAiQuota(target, force)
    if (seq === quotaSeq) {
      quota.value = res
      rememberQuota(target, res)
    }
  } catch (e) {
    if (seq === quotaSeq) {
      const hasCached = !force && quota.value && quota.value.provider === target
      if (!hasCached) {
        quota.value = null
        quotaError.value = String(e)
      }
    }
  } finally {
    if (seq === quotaSeq) quotaLoading.value = false
  }
}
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
    initial.aiProvider = provider.value
    initial.aiBaseUrl = baseUrl.value
    initial.aiModel = model.value
  } catch (e) {
    error.value = String(e)
  }
  try {
    const cfg = await api.getSearchConfig()
    searchConfig.value = cfg
    searchProvider.value = findSearchProvider(cfg.provider).id
    searchBaseUrl.value = cfg.base_url || ''
    initial.searchProvider = searchProvider.value
    initial.searchBaseUrl = searchBaseUrl.value
  } catch (e) {
    if (!error.value) error.value = String(e)
  }
  try {
    const info = await api.getDataLocation()
    dataInfo.value = info
    dataLocation.value = info.location === 'install' ? 'install' : 'app'
    initial.dataLocation = dataLocation.value
  } catch (e) {
    if (!error.value) error.value = String(e)
  }
  await loadMcpConfig()
  await loadCloudStatus()
  quota.value = cachedQuotaFor(provider.value)
  quotaError.value = ''
  loadQuota(false, Boolean(quota.value))
})

async function loadCloudStatus() {
  try {
    const status = await refreshCloudSync()
    if (!status) {
      if (!error.value && state.cloudSync.error) error.value = state.cloudSync.error
      return
    }
    cloud.value = status
    cloudServerUrl.value = status.server_url || 'https://notable.252123.xyz'
    if (!cloudEmail.value) cloudEmail.value = status.email || ''
    if (status.logged_in) await loadCloudSnapshots()
    else {
      cloudSnapshotSeq++
      cloudSnapshots.value = []
    }
  } catch (e) {
    if (!error.value) error.value = String(e)
  }
}

watch(
  () => state.cloudSync.last_backup_at,
  (value) => {
    if (!value) return
    cloud.value.last_backup_at = value
    if (cloud.value.logged_in) loadCloudSnapshots()
  }
)

async function loadCloudSnapshots() {
  if (!state.cloudSync.logged_in) return
  const seq = ++cloudSnapshotSeq
  const sessionKey = `${state.cloudSync.server_url}|${state.cloudSync.email}`
  cloudError.value = ''
  try {
    const list = await api.cloudListSnapshots()
    if (
      seq !== cloudSnapshotSeq ||
      !state.cloudSync.logged_in ||
      `${state.cloudSync.server_url}|${state.cloudSync.email}` !== sessionKey
    ) {
      return
    }
    cloudSnapshots.value = list
  } catch (e) {
    if (seq === cloudSnapshotSeq && state.cloudSync.logged_in) {
      cloudSnapshots.value = []
      cloudError.value = String(e)
    }
  }
}

async function refreshAiConfigState() {
  try {
    state.aiConfig = await api.getAiConfig()
  } catch {}
}

async function promptEmailCode(email) {
  return await promptDialog({
    title: '邮箱验证',
    message: `验证码已发送到 ${email}，请输入邮件中的 6 位验证码。`,
    placeholder: '6 位验证码',
    confirmText: '验证并注册'
  })
}

async function cloudAuth(register) {
  if (cloudBusy.value) return
  cloudBusy.value = true
  error.value = ''
  try {
    const server = cloudServerUrl.value
    const email = cloudEmail.value
    let result
    if (register) {
      const pending =
        pendingVerification &&
        pendingVerification.server === server &&
        pendingVerification.email === email
      if (pending) {
        const code = await promptEmailCode(email)
        if (!code) return
        result = await api.cloudRegister(server, email, cloudPassword.value, code.trim())
      } else {
        result = await api.cloudRegister(server, email, cloudPassword.value)
        if (result.verification_required) {
          pendingVerification = { server, email }
          const code = await promptEmailCode(email)
          if (!code) {
            showNotice('验证码已发送，再次点击注册并输入验证码')
            return
          }
          result = await api.cloudRegister(server, email, cloudPassword.value, code.trim())
        }
      }
      if (!result.logged_in) throw new Error('邮箱验证未完成，请重新点击注册')
      pendingVerification = null
    } else {
      result = await api.cloudLogin(server, email, cloudPassword.value)
    }
    if (!result.logged_in) throw new Error('登录未完成')
    cloud.value = result
    cloudServerUrl.value = result.server_url || server
    cloudPassword.value = ''
    forgetQuota('notable')
    if (provider.value === 'notable') quota.value = null
    await refreshCloudSync()
    await loadCloudSnapshots()
    await refreshAiConfigState()
    await loadQuota(provider.value === 'notable')
    showNotice(register ? '注册成功并已登录' : '登录成功')
  } catch (e) {
    error.value = String(e)
  } finally {
    cloudBusy.value = false
  }
}

const cloudRegisterNow = () => cloudAuth(true)
const cloudLoginNow = () => cloudAuth(false)

async function cloudLogoutNow() {
  if (cloudBusy.value) return
  if (state.cloudSync.status === 'syncing') {
    showNotice('正在同步，请稍候再退出')
    return
  }
  cloudBusy.value = true
  error.value = ''
  try {
    cloudSnapshotSeq++
    pendingVerification = null
    cloud.value = await api.cloudLogout()
    cloudSnapshots.value = []
    cloudError.value = ''
    forgetQuota('notable')
    if (provider.value === 'notable') {
      quota.value = null
      quotaError.value = ''
      quotaLoading.value = false
    }
    await refreshCloudSync()
    await refreshAiConfigState()
    if (provider.value !== 'notable') await loadQuota(true)
    showNotice('已退出云服务')
  } catch (e) {
    error.value = String(e)
  } finally {
    cloudBusy.value = false
  }
}

async function cloudCopyToken() {
  try {
    const token = await api.cloudGetToken()
    await navigator.clipboard.writeText(token)
    showNotice('已复制云访问令牌')
  } catch (e) {
    error.value = String(e)
  }
}

async function cloudCopyBackupKey() {
  try {
    const key = await api.cloudGetBackupKey()
    await navigator.clipboard.writeText(key)
    showNotice('已复制云同步密钥')
  } catch (e) {
    error.value = String(e)
  }
}

async function cloudImportBackupKey() {
  const key = await promptDialog({
    title: '导入云同步密钥',
    message: '粘贴另一台设备保存的云同步密钥，用于解密并同步云端数据。',
    placeholder: '64 位十六进制密钥',
    confirmText: '导入'
  })
  if (!key) return
  try {
    await api.cloudImportBackupKey(key)
    showNotice('已导入云同步密钥')
  } catch (e) {
    error.value = String(e)
  }
}

async function cloudBackupNow() {
  if (cloudBusy.value) return
  if (state.cloudSync.status === 'syncing') {
    showNotice('正在同步，请稍候')
    return
  }
  cloudBusy.value = true
  error.value = ''
  try {
    const ok = await runCloudBackup(true)
    if (!ok) throw new Error(state.cloudSync.error || '同步失败')
    cloud.value = await api.cloudStatus()
    await loadCloudSnapshots()
    showNotice(
      state.cloudSync.conflicts
        ? `同步完成，保留了 ${state.cloudSync.conflicts} 个冲突副本`
        : '已同步'
    )
  } catch (e) {
    error.value = String(e)
  } finally {
    cloudBusy.value = false
  }
}

async function cloudDeleteNow(snapshot) {
  if (cloudBusy.value) return
  const ok = await confirmDialog({
    title: '删除云端快照',
    message: '删除后无法恢复该快照。',
    confirmText: '删除',
    danger: true
  })
  if (!ok) return
  cloudBusy.value = true
  error.value = ''
  try {
    await api.cloudDeleteSnapshot(snapshot.id)
    await loadCloudSnapshots()
    showNotice('已删除云端快照')
  } catch (e) {
    error.value = String(e)
  } finally {
    cloudBusy.value = false
  }
}

async function prepareImportPreview(source) {
  const preview = await api.previewImportPackage(source)
  const resolutions = {}
  for (const note of preview.notes || []) {
    if (note.action === 'conflict') resolutions[note.uid] = 'db'
  }
  for (const board of preview.boards || []) {
    if (board.action === 'conflict') resolutions[board.uid] = 'db'
  }
  importResult.value = null
  importSource.value = source
  importPreview.value = preview
  importResolutions.value = resolutions
}

function applyMcpConfig(cfg) {
  mcpConfig.value = cfg
  mcpEnabled.value = Boolean(cfg.enabled)
  mcpWriteEnabled.value = Boolean(cfg.write_enabled)
}

async function loadMcpConfig() {
  try {
    applyMcpConfig(await api.getMcpConfig())
  } catch (e) {
    if (!error.value) error.value = String(e)
  }
}

async function toggleMcp(e) {
  const next = Boolean(e.target.checked)
  mcpBusy.value = true
  error.value = ''
  try {
    applyMcpConfig(await api.setMcpEnabled(next))
    showNotice(next ? 'MCP 已启用' : 'MCP 已关闭')
  } catch (err) {
    error.value = String(err)
    mcpEnabled.value = !next
    e.target.checked = mcpEnabled.value
  } finally {
    mcpBusy.value = false
  }
}

async function toggleMcpWrite(e) {
  const next = Boolean(e.target.checked)
  mcpBusy.value = true
  error.value = ''
  try {
    applyMcpConfig(await api.setMcpWriteEnabled(next))
    showNotice(next ? 'MCP 写权限已开启' : 'MCP 已设为只读')
  } catch (err) {
    error.value = String(err)
    mcpWriteEnabled.value = !next
    e.target.checked = mcpWriteEnabled.value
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

async function copyDatabaseRecoveryKey() {
  copyingRecoveryKey.value = true
  try {
    const key = await api.getDatabaseRecoveryKey()
    await navigator.clipboard.writeText(key)
    showNotice('已复制恢复密钥')
  } catch (e) {
    error.value = String(e)
  } finally {
    copyingRecoveryKey.value = false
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
    applyMcpConfig(await api.regenerateMcpToken())
    showNotice('已重新生成 Token')
  } catch (e) {
    error.value = String(e)
  } finally {
    mcpBusy.value = false
  }
}

let aiTimer = null
let aiDirty = false
let searchTimer = null
let searchDirty = false

async function applyAiConfig() {
  const base = baseUrl.value.trim()
  const modelName = model.value.trim()
  if (!base || !modelName) {
    error.value = '接口地址和模型不能为空'
    return
  }
  error.value = ''
  try {
    await api.saveAiConfig(provider.value, base, modelName)
    state.aiConfig = await api.getAiConfig()
  } catch (e) {
    error.value = String(e)
  }
}

function scheduleAiConfig() {
  aiDirty = true
  clearTimeout(aiTimer)
  aiTimer = setTimeout(() => {
    aiTimer = null
    aiDirty = false
    applyAiConfig()
  }, 350)
}

function flushAiConfig() {
  clearTimeout(aiTimer)
  aiTimer = null
  if (!aiDirty) return
  aiDirty = false
  applyAiConfig()
}

async function applyAiKey() {
  const key = apiKey.value.trim()
  if (!key) return
  const target = provider.value
  error.value = ''
  try {
    await api.saveApiKey(target, key)
    apiKey.value = ''
    forgetQuota()
    state.aiConfig = await api.getAiConfig()
    await loadQuota(true)
  } catch (e) {
    error.value = String(e)
  }
}

async function applySearchConfig() {
  const base = currentSearchProvider.value.needsUrl ? searchBaseUrl.value.trim() : ''
  if (currentSearchProvider.value.needsUrl && !base) {
    error.value = 'SearXNG 地址不能为空'
    return
  }
  error.value = ''
  try {
    await api.saveSearchConfig(searchProvider.value, base)
    searchConfig.value = await api.getSearchConfig()
  } catch (e) {
    error.value = String(e)
  }
}

function scheduleSearchConfig() {
  searchDirty = true
  clearTimeout(searchTimer)
  searchTimer = setTimeout(() => {
    searchTimer = null
    searchDirty = false
    applySearchConfig()
  }, 500)
}

function flushSearchConfig() {
  clearTimeout(searchTimer)
  searchTimer = null
  if (!searchDirty) return
  searchDirty = false
  applySearchConfig()
}

async function applySearchKey() {
  const key = searchKey.value.trim()
  if (!key || searchProvider.value === 'bing') return
  error.value = ''
  try {
    await api.saveSearchApiKey(searchProvider.value, key)
    searchKey.value = ''
    searchConfig.value = await api.getSearchConfig()
  } catch (e) {
    error.value = String(e)
  }
}

function flushPendingSettings() {
  flushAiConfig()
  flushSearchConfig()
  applyAiKey()
  applySearchKey()
}

watch(autoSave, (on) => {
  state.autoSave = on
})
watch(autoSaveDelay, (delay) => {
  state.autoSaveDelay = Number(delay) * 1000
})

onBeforeUnmount(() => {
  flushPendingSettings()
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

const clearKey = () =>
  run(async () => {
    const target = provider.value
    await api.saveApiKey(target, '')
    apiKey.value = ''
    forgetQuota()
    state.aiConfig = await api.getAiConfig()
    await loadQuota(true)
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
  clearTimeout(aiTimer)
  aiTimer = null
  aiDirty = false
  applyAiConfig()
  quotaError.value = ''
  quota.value = cachedQuotaFor(next.id)
  loadQuota(false, Boolean(quota.value))
}

function onSearchProviderChange(e) {
  const next = findSearchProvider(e.target.value)
  searchProvider.value = next.id
  searchKey.value = ''
  clearTimeout(searchTimer)
  searchTimer = null
  searchDirty = false
  applySearchConfig()
}

async function applyDataLocation(location) {
  if (location === dataInfo.value.location) {
    dataLocation.value = location
    return
  }
  const previous = dataLocation.value
  dataLocation.value = location
  const ok = await run(async () => {
    const info = await api.setDataLocation(location)
    dataInfo.value = info
    dataLocation.value = info.location === 'install' ? 'install' : 'app'
    showNotice('存储位置已更新')
  })
  if (!ok) dataLocation.value = previous
}

const clearSearchKey = () =>
  run(async () => {
    await api.saveSearchApiKey(searchProvider.value, '')
    searchKey.value = ''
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
    await run(() => prepareImportPreview(source))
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
    <div class="settings-scroll" data-guide="settings-content">
      <div class="settings-page" data-guide="settings-page">
        <p v-if="error" class="settings-error">{{ error }}</p>
        <div class="settings-group">
          <div class="settings-group-head">
            <span class="settings-group-title">AI 接口</span>
            <span
              class="status-badge"
              :class="{ on: hasSavedKey || !keyRequired }"
              >{{ aiStatusLabel }}</span
            >
          </div>
          <div class="settings-grid-2" :class="{ 'single-col': provider === 'notable' }">
            <div class="settings-field">
              <label for="ai-provider">接口提供商</label>
              <select
                id="ai-provider"
                :class="{
                  'setting-modified': aiProviderModified,
                  'provider-notable': provider === 'notable'
                }"
                :value="provider"
                :disabled="saving"
                @change="onProviderChange"
              >
                <option
                  v-for="p in AI_PROVIDERS"
                  :key="p.id"
                  :value="p.id"
                  :class="{ 'provider-option-notable': p.id === 'notable' }"
                >
                  {{ p.name }}
                </option>
              </select>
            </div>
            <div v-if="provider !== 'notable'" class="settings-field">
              <label for="ai-model">模型</label>
              <input
                id="ai-model"
                v-model="model"
                :class="{ 'setting-modified': aiModelModified }"
                autocomplete="off"
                :placeholder="currentProvider.model || '模型名称'"
                @input="scheduleAiConfig"
                @change="flushAiConfig"
              />
            </div>
          </div>
          <div class="settings-field">
            <label for="ai-base">接口地址</label>
            <input
              id="ai-base"
              v-model="baseUrl"
              :class="{ 'setting-modified': aiBaseModified }"
              autocomplete="off"
              :placeholder="currentProvider.base || 'https://example.com/v1'"
              @input="scheduleAiConfig"
              @change="flushAiConfig"
            />
          </div>
          <template v-if="provider !== 'notable'">
            <div class="settings-field">
              <label for="ai-key">API Key</label>
              <input
                id="ai-key"
                v-model="apiKey"
                :class="{ 'setting-modified': aiKeyModified }"
                type="password"
                autocomplete="off"
                :placeholder="keyRequired ? '留空则保持不变' : '本地 / 自定义服务可留空'"
                @change="applyAiKey"
                @keydown.enter.prevent="applyAiKey"
              />
            </div>
            <div v-if="hasSavedKey" class="settings-field-actions">
              <button class="settings-btn danger" :disabled="saving" @click="clearKey">
                <Icon name="trash" :size="13" /> 清除已保存的 Key
              </button>
            </div>
          </template>
          <div
            v-if="quotaSupported"
            class="ai-quota-card"
            :class="`tone-${quotaView?.tone || 'normal'}`"
          >
            <div class="ai-quota-head">
              <span class="ai-quota-kind">{{
                quotaView?.kindLabel || (provider === 'notable' ? '每日额度' : '账户余额')
              }}</span>
              <button
                class="ai-quota-refresh"
                :disabled="quotaLoading"
                title="刷新额度"
                aria-label="刷新额度"
                @click="loadQuota(true)"
              >
                <Icon name="restore" :size="13" class="icon" />
                <span v-if="quotaLoading">刷新中…</span>
              </button>
            </div>
            <div v-if="quotaLoading && !quotaView" class="ai-quota-state">正在查询额度…</div>
            <div v-else-if="quotaError" class="ai-quota-state error">
              额度查询失败：{{ quotaError }}
            </div>
            <template v-else-if="quotaView">
              <div class="ai-quota-main">
                <span class="ai-quota-main-label">{{ quotaView.mainLabel }}</span>
                <div class="ai-quota-main-line">
                  <strong class="ai-quota-main-value">{{ quotaView.mainValue }}</strong>
                  <span v-if="quotaView.mainUnit" class="ai-quota-main-unit">{{
                    quotaView.mainUnit
                  }}</span>
                </div>
              </div>
              <div
                v-if="quotaView.percent !== null && quotaView.percent !== undefined"
                class="ai-quota-progress-row"
              >
                <div class="ai-quota-progress-track">
                  <div
                    class="ai-quota-progress-fill"
                    :style="{ width: `${quotaView.percent}%` }"
                  ></div>
                </div>
                <span class="ai-quota-progress-percent">{{ quotaView.percent }}%</span>
              </div>
              <div v-if="quotaView.facts.length" class="ai-quota-facts">
                <span v-for="item in quotaView.facts" :key="item.label" class="ai-quota-fact">
                  <span>{{ item.label }}</span>
                  <strong>{{ item.value }}</strong>
                </span>
              </div>
            </template>
            <div v-else class="ai-quota-state">暂无额度数据</div>
          </div>
        </div>

        <div class="settings-group">
          <span class="settings-group-title">联网搜索</span>
          <div class="settings-field">
            <label for="search-provider">搜索提供商</label>
            <select
              id="search-provider"
              :class="{ 'setting-modified': searchProviderModified }"
              :value="searchProvider"
              :disabled="saving"
              @change="onSearchProviderChange"
            >
              <option v-for="p in SEARCH_PROVIDERS" :key="p.id" :value="p.id">
                {{ p.name }}
              </option>
            </select>
          </div>
          <div v-if="currentSearchProvider.needsUrl" class="settings-field">
            <label for="searxng-url">SearXNG 地址</label>
            <input
              id="searxng-url"
              v-model="searchBaseUrl"
              :class="{ 'setting-modified': searchBaseModified }"
              autocomplete="off"
              placeholder="https://searx.example.com"
              @input="scheduleSearchConfig"
              @change="flushSearchConfig"
            />
          </div>
          <div v-if="searchProvider !== 'bing'" class="settings-field">
            <label for="search-api-key">
              {{ currentSearchProvider.name }} API Key{{
                currentSearchProvider.requiresKey ? '' : '（可选）'
              }}
            </label>
            <input
              id="search-api-key"
              v-model="searchKey"
              :class="{ 'setting-modified': searchKeyModified }"
              type="password"
              autocomplete="off"
              :placeholder="
                searchHasSavedKey
                  ? '已保存，留空则保持不变'
                  : currentSearchProvider.requiresKey
                    ? '输入 API Key'
                    : '可选'
              "
              @change="applySearchKey"
              @keydown.enter.prevent="applySearchKey"
            />
          </div>
          <div v-if="searchHasSavedKey" class="settings-field-actions">
            <button class="settings-btn danger" :disabled="saving" @click="clearSearchKey">
              <Icon name="trash" :size="13" /> 清除已保存的 {{ currentSearchProvider.name }} Key
            </button>
          </div>
        </div>

        <div class="settings-group">
          <span class="settings-group-title">编辑</span>
          <label class="settings-check" :class="{ 'setting-modified': autoSaveModified }">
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
            <select
              id="auto-save-delay"
              v-model.number="autoSaveDelay"
              :class="{ 'setting-modified': autoSaveDelayModified }"
              :disabled="saving || !autoSave"
            >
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
            <div
              class="settings-radio-grid"
              :class="{ 'setting-modified': dataLocationModified }"
            >
              <label class="settings-radio">
                <input
                  type="radio"
                  name="data-location"
                  value="app"
                  :checked="dataLocation === 'app'"
                  :disabled="saving"
                  @change="applyDataLocation('app')"
                />
                <span class="settings-radio-text">
                  <strong>应用数据目录（默认）</strong>
                  <small>{{ dataInfo.app_dir || '加载中…' }}</small>
                </span>
              </label>
              <label class="settings-radio">
                <input
                  type="radio"
                  name="data-location"
                  value="install"
                  :checked="dataLocation === 'install'"
                  :disabled="saving"
                  @change="applyDataLocation('install')"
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
            <span class="settings-group-title">数据库加密</span>
            <span class="status-badge on">已加密</span>
          </div>
          <div class="settings-row">
            <button
              class="settings-btn"
              :disabled="copyingRecoveryKey"
              @click="copyDatabaseRecoveryKey"
            >
              <Icon name="save" :size="13" />
              {{ copyingRecoveryKey ? '复制中…' : '复制恢复密钥' }}
            </button>
          </div>
        </div>

        <div class="settings-group">
          <div class="settings-group-head">
            <span class="settings-group-title">云服务（实验）</span>
            <span class="status-badge" :class="{ on: cloud.logged_in }">{{
              cloud.logged_in ? '已登录' : '未登录'
            }}</span>
          </div>
          <template v-if="!cloud.logged_in">
            <div class="settings-field">
              <label for="cloud-server">服务器地址</label>
              <input
                id="cloud-server"
                v-model="cloudServerUrl"
                autocomplete="off"
                placeholder="https://notable.252123.xyz"
              />
            </div>
            <div class="settings-field">
              <label for="cloud-email">邮箱</label>
              <input
                id="cloud-email"
                v-model="cloudEmail"
                autocomplete="username"
                placeholder="you@example.com"
              />
            </div>
            <div class="settings-field">
              <label for="cloud-password">密码</label>
              <input
                id="cloud-password"
                v-model="cloudPassword"
                type="password"
                autocomplete="current-password"
                placeholder="至少 8 位"
                @keydown.enter.prevent="cloudLoginNow"
              />
            </div>
            <div class="settings-row">
              <span class="settings-row-buttons">
                <button class="settings-btn primary" :disabled="cloudBusy" @click="cloudLoginNow">
                  登录
                </button>
                <button class="settings-btn" :disabled="cloudBusy" @click="cloudRegisterNow">
                  注册
                </button>
              </span>
            </div>
          </template>
          <template v-else>
            <div class="settings-row">
              <span class="settings-field-label">{{ cloud.email }} @ {{ cloud.server_url }}</span>
            </div>
            <div class="settings-row">
              <span class="settings-field-label">AI 代理地址：{{ cloud.server_url }}/v1/ai</span>
            </div>
            <div class="settings-row">
              <span class="settings-row-buttons">
                <button
                  class="settings-btn primary"
                  :disabled="cloudBusy || state.cloudSync.status === 'syncing'"
                  @click="cloudBackupNow"
                >
                  <Icon name="save" :size="13" />
                  {{
                    cloudBusy || state.cloudSync.status === 'syncing' ? '处理中…' : '立即同步'
                  }}
                </button>
                <button
                  class="settings-btn"
                  :disabled="cloudBusy"
                  @click="loadCloudSnapshots"
                >
                  <Icon name="restore" :size="13" /> 刷新快照
                </button>
                <button class="settings-btn" :disabled="cloudBusy" @click="cloudCopyToken">
                  <Icon name="link" :size="13" /> 复制访问令牌
                </button>
                <button class="settings-btn danger" :disabled="cloudBusy" @click="cloudLogoutNow">
                  退出登录
                </button>
              </span>
            </div>
            <div class="settings-row">
              <span class="settings-field-label">
                <template v-if="state.cloudSync.status === 'syncing'">正在同步…</template>
                <template v-else-if="state.cloudSync.status === 'error'">
                  同步失败：{{ state.cloudSync.error }}
                </template>
                <template v-else-if="state.cloudSync.dirty">等待同步…</template>
                <template v-else-if="state.cloudSync.last_backup_at">
                  已自动同步<span v-if="state.cloudSync.conflicts"
                    >（保留 {{ state.cloudSync.conflicts }} 个冲突副本）</span
                  >
                  · 上次 {{ new Date(state.cloudSync.last_backup_at).toLocaleString() }}
                </template>
                <template v-else>自动同步已开启</template>
              </span>
            </div>
            <div class="settings-row">
              <span class="settings-row-buttons">
                <button class="settings-btn" :disabled="cloudBusy" @click="cloudCopyBackupKey">
                  <Icon name="link" :size="13" /> 复制同步密钥
                </button>
                <button class="settings-btn" :disabled="cloudBusy" @click="cloudImportBackupKey">
                  <Icon name="folder" :size="13" /> 导入同步密钥
                </button>
              </span>
            </div>
            <p v-if="cloudError" class="cloud-error">{{ cloudError }}</p>
            <div v-if="cloudSnapshots.length" class="cloud-snapshots">
              <div v-for="s in cloudSnapshots" :key="s.id" class="cloud-snapshot-row">
                <span class="cloud-snapshot-meta">
                  <strong>{{ new Date(s.created_at).toLocaleString() }}</strong>
                  <small>{{ (s.size_bytes / 1024).toFixed(1) }} KB · {{ s.sha256.slice(0, 8) }}</small>
                </span>
                <span class="settings-row-buttons">
                  <button
                    class="settings-btn danger"
                    :disabled="cloudBusy"
                    @click="cloudDeleteNow(s)"
                  >
                    删除
                  </button>
                </span>
              </div>
            </div>
            <div v-else class="settings-row">
              <span class="settings-field-label">暂无云端快照</span>
            </div>
          </template>
        </div>

        <div class="settings-group">
          <div class="settings-group-head">
            <span class="settings-group-title">外部连接（MCP）</span>
            <span class="status-badge" :class="{ on: mcpEnabled }">{{
              mcpEnabled ? (mcpWriteEnabled ? '读写' : '只读') : '未启用'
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
            <label class="settings-check">
              <input
                type="checkbox"
                class="settings-check-input"
                :checked="mcpWriteEnabled"
                :disabled="mcpBusy"
                @change="toggleMcpWrite"
              />
              <span class="settings-check-box" aria-hidden="true">
                <Icon v-if="mcpWriteEnabled" name="check" :size="12" />
              </span>
              <span>允许写入（默认只读；开启后写入仍会进入待确认队列）</span>
            </label>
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

        <div class="settings-group" data-guide="settings-help">
          <span class="settings-group-title">帮助</span>
          <div class="settings-row">
            <button
              class="settings-btn"
              data-guide="settings-guide"
              @click="emit('open-guide')"
            >
              <Icon name="book-open" :size="13" /> 使用引导
            </button>
          </div>
        </div>

        <div v-if="notice" class="settings-actions">
          <span class="settings-saved">{{ notice }}</span>
        </div>
      </div>
    </div>
  </div>
</template>
