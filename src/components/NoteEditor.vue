<script setup>
import { computed, onBeforeUnmount, onMounted, ref, watch } from 'vue'
import { state, persistNote, openNote, newStudyNote, openStudyNote, refreshTree } from '../store.js'
import * as api from '../lib/api.js'
import { setFlusher, clearFlusher } from '../lib/saveBridge.js'
import { loadVditor } from '../lib/vditorLoader.js'
import { alertDialog } from '../dialog.js'
import LinkPicker from './LinkPicker.vue'
import Icon from './Icon.vue'

const props = defineProps({
  embedded: { type: Boolean, default: false }
})
const pickerOpen = ref(false)
const addingChild = ref(false)
const visibilityMenuOpen = ref(false)
const togglingAiVisibility = ref(false)
const AI_VISIBILITY_OPTIONS = [
  { value: 'inherit', label: '跟随父级' },
  { value: 'private', label: '设为私密区（含子笔记）' },
  { value: 'allow', label: '单笔记可见（例外）' },
  { value: 'deny', label: '单笔记隐藏（例外）' }
]
const editorEl = ref(null)
const childNotes = computed(() => {
  if (!state.note) return []
  return state.flat
    .filter((n) => n.parent_id === state.note.id && !n.board_only)
    .sort((a, b) => (a.title || '').localeCompare(b.title || '', 'zh-Hans-CN'))
})
const crumbs = computed(() => {
  if (!props.embedded || !state.note) return []
  const map = new Map(state.flat.map((n) => [n.id, n]))
  const out = []
  const seen = new Set()
  let cur = state.note
  while (cur && !seen.has(cur.id)) {
    seen.add(cur.id)
    out.unshift(cur)
    cur = cur.parent_id != null ? map.get(cur.parent_id) : null
  }
  return out
})
const tools = [
  ['undo', 'undo', '撤销'],
  ['redo', 'redo', '重做'],
  null,
  ['bold', 'bold', '粗体'],
  ['italic', 'italic', '斜体'],
  ['strike', 'strike', '删除线'],
  null,
  ['list', 'list', '无序列表'],
  ['ordered-list', 'ordered-list', '有序列表'],
  ['quote', 'quote', '引用'],
  ['inline-code', 'code', '行内代码'],
  null
]
let vditor = null
let ready = false
let unmounted = false
const editorReady = ref(false)
let renderedId = null
let pending = null
let saving = null
let autoSaveTimer = null
let composing = false
let baseline = state.note?.content || ''
let baselineTitle = state.note?.title || ''
const snapshot = () => ({ id: state.note.id, title: state.note.title, content: state.note.content })
const withNewline = (v) => (v && !v.endsWith('\n') ? `${v}\n` : v)
const editorValue = () => (ready && vditor ? withNewline(vditor.getValue()) : state.note?.content || '')
const isEditorDirty = () => {
  if (!state.note) return false
  return state.note.title !== baselineTitle || editorValue() !== baseline
}

function clearAutoSave() {
  if (autoSaveTimer != null) {
    clearTimeout(autoSaveTimer)
    autoSaveTimer = null
  }
}

function scheduleAutoSave() {
  clearAutoSave()
  if (composing || !state.autoSave) return
  autoSaveTimer = setTimeout(() => {
    autoSaveTimer = null
    if (composing || !state.autoSave || !state.note || state.note.id !== renderedId) return
    if (!pending && !isEditorDirty()) return
    saveNow().catch(() => {})
  }, Math.max(200, Number(state.autoSaveDelay) || 1000))
}

function onCompositionStart() {
  composing = true
  clearAutoSave()
}

function onCompositionEnd() {
  composing = false
  if (pending || isEditorDirty()) scheduleAutoSave()
}

function markDirty() {
  if (!state.note) return
  if (!isEditorDirty()) {
    pending = null
    clearAutoSave()
    if (!saving) state.saveState = '已保存'
    return
  }
  pending = snapshot()
  state.saveState = '未保存'
  scheduleAutoSave()
}

async function saveNow() {
  if (!state.note) return
  syncFromEditor()
  if (saving) {
    const current = saving
    const ok = await current
    if (saving === current) saving = null
    if (!ok) return
    syncFromEditor()
  }
  if (!pending) {
    if (!isEditorDirty()) return
    pending = snapshot()
  }
  await flush()
}

async function flush() {
  if (saving) return true
  if (!pending) return true
  clearAutoSave()
  const p = pending
  pending = null
  state.saveState = '保存中…'
  saving = (async () => {
    try {
      const saved = await persistNote(p)
      if (!pending && p.id === state.note?.id) {
        state.note.content = saved
        if (ready && vditor && withNewline(vditor.getValue()) !== saved) vditor.setValue(saved)
        baseline = ready && vditor ? withNewline(vditor.getValue()) : saved
        baselineTitle = state.note.title
      }
    } catch (e) {
      if (!pending) pending = p
      state.saveState = '保存失败'
      await alertDialog({ title: '保存失败', message: String(e) })
      return false
    }
    if (!pending) state.saveState = '已保存'
    if (p.id === state.note?.id) {
      try {
        state.backlinks = await api.backlinks(p.id)
      } catch {}
    }
    return true
  })()
  try {
    return await saving
  } finally {
    saving = null
  }
}

async function flushForClose() {
  syncFromEditor()
  clearAutoSave()
  while (saving || pending) {
    if (saving) {
      const current = saving
      const ok = await current
      if (!ok) return false
      if (saving === current) saving = null
      continue
    }
    if (!(await flush())) return false
  }
  return true
}

function waitForSaving() {
  if (!saving) return null
  return (async () => {
    while (saving) {
      const current = saving
      await current
      if (saving === current) saving = null
    }
  })()
}

function syncFromEditor() {
  if (!ready || !vditor || !state.note || state.note.id !== renderedId) return
  const value = withNewline(vditor.getValue())
  if (value === state.note.content) {
    if (pending && !isEditorDirty()) markDirty()
    return
  }
  state.note.content = value
  markDirty()
}

function hasPendingChanges() {
  if (ready && vditor && state.note) {
    try {
      if (withNewline(vditor.getValue()) !== baseline) return true
    } catch {}
  }
  if (state.note && state.note.title !== baselineTitle) return true
  return !!pending || !!saving
}

function discardPending() {
  clearAutoSave()
  if (ready && vditor && state.note) {
    // 让编辑器内容和内存状态对齐，随后的卸载/切换就不会再把这份内容写回。
    state.note.content = withNewline(vditor.getValue())
    baseline = withNewline(vditor.getValue())
    baselineTitle = state.note.title
  }
  pending = null
  if (!saving) state.saveState = '已保存'
}

function loadValue() {
  if (!ready || !vditor) return
  const keepPending = Boolean(pending && state.note && pending.id === state.note.id)
  if (!keepPending) clearAutoSave()
  vditor.setValue(state.note?.content || '', true)
  renderedId = state.note?.id ?? null
  if (keepPending) {
    // 编辑器就绪前已经发生的编辑仍待保存，不能用当前内容覆盖已保存基线。
    state.saveState = '未保存'
    if (state.autoSave) scheduleAutoSave()
    return
  }
  baseline = state.note ? withNewline(vditor.getValue()) : ''
  baselineTitle = state.note?.title ?? ''
  if (!saving) state.saveState = '已保存'
}

function insertLink(n) {
  const title = (n.title || '未命名笔记').replace(/([\\\[\]*_`])/g, '\\$1')
  const token = `[${title}](note:${n.id})`
  if (ready && vditor) {
    vditor.insertValue(token)
    state.note.content = vditor.getValue()
  } else {
    state.note.content = (state.note.content || '') + token
  }
  pickerOpen.value = false
  markDirty()
}

function exec(name) {
  vditor?.vditor?.toolbar?.elements?.[name]?.children?.[0]?.click()
  setTimeout(syncFromEditor, 0)
}

const aiVisibilityTitle = computed(() => {
  if (!state.note) return ''
  if (state.note.ai_visibility === 'private') return '私密区根：自己及子笔记默认对 AI 不可见'
  if (state.note.ai_visibility === 'allow') return '单笔记可见例外'
  if (state.note.ai_visibility === 'deny') return '单笔记隐藏例外'
  return state.note.ai_visible ? '对 AI 可见（跟随父级）' : '继承自私密区：对 AI 不可见'
})

const aiVisibilityIcon = computed(() => {
  if (state.note?.ai_visibility === 'private') return 'lock'
  return state.note?.ai_visible ? 'eye' : 'eye-off'
})

async function setAiVisibility(visibility) {
  if (!state.note || togglingAiVisibility.value) return
  visibilityMenuOpen.value = false
  togglingAiVisibility.value = true
  try {
    await api.setNoteAiVisibility(state.note.id, visibility)
    state.note.ai_visibility = visibility
    await refreshTree()
    const fresh = state.flat.find((n) => n.id === state.note?.id)
    if (fresh) {
      state.note.ai_visibility = fresh.ai_visibility
      state.note.ai_visible = fresh.ai_visible
    }
  } catch (e) {
    await alertDialog({ title: '设置 AI 可见性失败', message: String(e) })
  } finally {
    togglingAiVisibility.value = false
  }
}

function appendContent(text) {
  if (!state.note) return false
  const chunk = String(text ?? '').trim()
  if (!chunk) return false
  const current = ready && vditor ? vditor.getValue() : state.note.content || ''
  const base = current.replace(/\s+$/, '')
  const next = base ? `${base}\n\n${chunk}\n` : `${chunk}\n`
  if (ready && vditor) vditor.setValue(next, false)
  state.note.content = next
  markDirty()
  return true
}

function openInCurrent(id) {
  return props.embedded ? openStudyNote(id) : openNote(id)
}

async function addChild() {
  if (!state.note || !props.embedded || addingChild.value) return
  addingChild.value = true
  try {
    await newStudyNote(state.note.id)
  } finally {
    addingChild.value = false
  }
}

defineExpose({ appendContent })

function onKey(e) {
  if (e.key === 'Escape' && visibilityMenuOpen.value) {
    visibilityMenuOpen.value = false
    return
  }
  if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === 's') {
    e.preventDefault()
    saveNow()
  }
}

function focusEditorEnd() {
  if (!ready || !vditor) return
  vditor.focus()
  const pre = editorEl.value?.querySelector('.vditor-ir pre.vditor-reset')
  if (!pre) return
  const range = document.createRange()
  range.selectNodeContents(pre)
  range.collapse(false)
  const sel = window.getSelection()
  sel.removeAllRanges()
  sel.addRange(range)
}

async function openExternalLink(href) {
  try {
    await api.openExternal(href)
  } catch (e) {
    await alertDialog({ title: '无法打开链接', message: String(e) })
  }
}

function openHref(href) {
  const url = String(href || '').trim()
  const m = url.match(/^note:(\d+)$/)
  if (m) {
    openInCurrent(Number(m[1]))
    return true
  }
  if (/^https?:\/\//i.test(url)) {
    openExternalLink(url)
    return true
  }
  return false
}

function onEditorClick(e) {
  const a = e.target.closest?.('a')
  if (a && openHref(a.getAttribute('href') || '')) {
    e.preventDefault()
    e.stopPropagation()
    return
  }
  // IR 模式下链接是 data-type="a" 的节点；展开态用 Ctrl+点击打开
  const linkNode = e.target.closest?.('[data-type="a"]')
  if (linkNode && (e.ctrlKey || e.metaKey)) {
    const marker = linkNode.querySelector('.vditor-ir__marker--link')
    const m = (marker?.textContent || '').trim().match(/^note:(\d+)$/)
    if (m) {
      e.preventDefault()
      e.stopPropagation()
      openInCurrent(Number(m[1]))
    }
  }
}

const editorError = ref(false)
let loadingEditor = false

async function initEditor() {
  if (loadingEditor || unmounted || vditor) return
  loadingEditor = true
  editorError.value = false
  try {
    await new Promise((resolve) => {
      let done = false
      const finish = () => {
        if (done) return
        done = true
        resolve()
      }
      if (typeof requestAnimationFrame === 'function') requestAnimationFrame(finish)
      setTimeout(finish, 50)
    })
    if (unmounted) return
    const Vditor = await loadVditor()
    if (unmounted || !editorEl.value) return
    vditor = new Vditor(editorEl.value, {
      mode: 'ir',
      theme: 'dark',
      cdn: '/vditor',
      height: 'auto',
      toolbar: [
        'undo',
        'redo',
        'bold',
        'italic',
        'strike',
        'list',
        'ordered-list',
        'quote',
        'inline-code'
      ],
      cache: { enable: false },
      preview: {
        theme: { current: 'dark' },
        hljs: { style: 'atom-one-dark' },
        markdown: { sanitize: false }
      },
      link: {
        isOpen: false,
        click: (marker) => {
          openHref((marker?.textContent || '').trim())
        }
      },
      value: state.note?.content || '',
      input: syncFromEditor,
      after: () => {
        ready = true
        loadValue()
        editorReady.value = true
        // 空笔记不抢焦点，避免打开后立刻进入编辑状态。
        if ((state.note?.content || '').trim()) vditor?.focus()
      }
    })
  } catch (e) {
    editorError.value = true
    if (!unmounted) await alertDialog({ title: '编辑器加载失败', message: String(e) })
  } finally {
    loadingEditor = false
  }
}

onMounted(() => {
  setFlusher(flushForClose, hasPendingChanges, discardPending, waitForSaving)
  window.addEventListener('keydown', onKey)
  initEditor()
})

watch(
  () => state.note?.id,
  async () => {
    await flush()
    loadValue()
  }
)

watch(
  () => state.note?.title,
  (title) => {
    if (pending && pending.id === state.note?.id) {
      pending.title = title
    } else if (state.note?.id === renderedId) {
      // 从侧栏/看板等外部重命名时同步基准，避免误判为有未保存修改。
      baselineTitle = title
    }
  }
)

watch(
  () => state.note?.content,
  (content) => {
    // AI 追加/覆盖当前笔记等外部修改后，重新载入编辑器，避免界面里的旧内容覆盖新内容。
    if (!state.note || state.note.id !== renderedId || pending || saving) return
    if (content === editorValue()) return
    loadValue()
  }
)

watch(
  () => state.autoSave,
  (on) => {
    if (!on) {
      clearAutoSave()
      return
    }
    if (pending || isEditorDirty()) scheduleAutoSave()
  }
)

watch(
  () => state.autoSaveDelay,
  () => {
    if (state.autoSave && (pending || isEditorDirty())) scheduleAutoSave()
  }
)

onBeforeUnmount(() => {
  unmounted = true
  window.removeEventListener('keydown', onKey)
  clearAutoSave()
  flushForClose().then((ok) => {
    if (ok) clearFlusher(flushForClose)
  })
  vditor?.destroy()
  vditor = null
  ready = false
})
</script>
<template>
  <div class="editor" :class="{ embedded: props.embedded }" v-if="state.note">
    <div v-if="props.embedded && crumbs.length > 1" class="embedded-crumbs">
      <template v-for="(c, i) in crumbs" :key="c.id">
        <button v-if="i < crumbs.length - 1" class="crumb" @click="openInCurrent(c.id)">
          {{ c.title || '未命名笔记' }}
        </button>
        <span v-else class="crumb current">{{ c.title || '未命名笔记' }}</span>
        <Icon v-if="i < crumbs.length - 1" name="chevron-right" :size="11" />
      </template>
    </div>
    <div class="editor-head">
      <input
        class="title-input"
        v-model="state.note.title"
        autocomplete="off"
        @input="markDirty"
        placeholder="未命名笔记"
        aria-label="笔记标题"
      />
      <div class="editor-tools">
        <template v-for="(t, i) in tools" :key="i">
          <span v-if="!t" class="tool-sep"></span>
          <button
            v-else
            class="icon-btn"
            :title="t[2]"
            :aria-label="t[2]"
            @mousedown.prevent
            @click="exec(t[0])"
          >
            <Icon :name="t[1]" :size="16" />
          </button>
        </template>
        <button
          v-if="props.embedded"
          class="icon-btn"
          title="新建子笔记"
          aria-label="新建子笔记"
          :disabled="addingChild"
          @click="addChild"
        >
          <Icon name="plus" :size="16" />
        </button>
        <div v-if="!state.note.external_path" class="ai-visibility-wrap">
          <button
            class="icon-btn"
            data-guide="visibility"
            :class="{
              'ai-visibility-active': !state.note.ai_visible,
              'ai-visibility-inherited': !state.note.ai_visible && state.note.ai_visibility === 'inherit'
            }"
            :title="aiVisibilityTitle"
            :aria-label="aiVisibilityTitle"
            :aria-expanded="visibilityMenuOpen"
            :disabled="togglingAiVisibility"
            @click.stop="visibilityMenuOpen = !visibilityMenuOpen"
          >
            <Icon :name="aiVisibilityIcon" :size="16" />
          </button>
          <div
            v-if="visibilityMenuOpen"
            class="ai-visibility-menu"
            role="menu"
            @click.stop
          >
            <button
              v-for="option in AI_VISIBILITY_OPTIONS"
              :key="option.value"
              type="button"
              role="menuitemradio"
              :aria-checked="state.note.ai_visibility === option.value"
              :class="{ active: state.note.ai_visibility === option.value }"
              @click="setAiVisibility(option.value)"
            >
              <span>{{ option.label }}</span>
              <Icon v-if="state.note.ai_visibility === option.value" name="check" :size="13" />
            </button>
          </div>
        </div>
        <div
          v-if="visibilityMenuOpen && !state.note.external_path"
          class="ai-visibility-backdrop"
          @click="visibilityMenuOpen = false"
        ></div>
        <button
          class="icon-btn"
          title="插入笔记链接"
          aria-label="插入笔记链接"
          @click="pickerOpen = true"
        >
          <Icon name="link" :size="16" />
        </button>
        <button class="icon-btn" title="保存 (Ctrl+S)" aria-label="保存" @click="saveNow">
          <Icon name="save" :size="16" />
        </button>
        <span
          class="save-status"
          :class="{
            dirty: state.saveState !== '已保存' && state.saveState !== '保存失败',
            error: state.saveState === '保存失败'
          }"
          >{{ state.saveState }}</span
        >
      </div>
    </div>
    <div class="editor-body" @click.self="focusEditorEnd">
      <template v-if="!editorReady">
        <pre class="editor-loading">{{ state.note.content || '' }}</pre>
        <div v-if="editorError" class="editor-error">
          <span>编辑器加载失败</span>
          <button class="primary" type="button" @click="initEditor">重试</button>
        </div>
      </template>
      <div
        class="vditor-wrap"
        ref="editorEl"
        @input="syncFromEditor"
        @compositionstart="onCompositionStart"
        @compositionend="onCompositionEnd"
        @click.capture="onEditorClick"
      ></div>
      <div v-if="childNotes.length" class="child-notes">
        <button v-for="n in childNotes" :key="n.id" class="child-note" @click="openInCurrent(n.id)">
          <Icon name="note" :size="14" class="child-note-icon" />
          <span class="child-note-title">{{ n.title || '未命名笔记' }}</span>
          <Icon name="chevron-right" :size="13" class="child-note-arrow" />
        </button>
      </div>
    </div>
    <div class="backlinks" v-if="state.backlinks.length">
      <span>反向链接</span>
      <a v-for="b in state.backlinks" :key="b.id" href="#" @click.prevent="openInCurrent(b.id)">{{
        b.title || '未命名笔记'
      }}</a>
    </div>
    <LinkPicker v-if="pickerOpen" @close="pickerOpen = false" @pick="insertLink" />
  </div>
</template>
