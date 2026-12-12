<script setup>
import { computed, onBeforeUnmount, onMounted, ref, watch } from 'vue'
import Vditor from 'vditor'
import 'vditor/dist/index.css'
import { state, persistNote, openNote } from '../store'
import * as api from '../lib/api'
import { setFlusher, clearFlusher } from '../lib/saveBridge'
import { alertDialog } from '../dialog'
import LinkPicker from './LinkPicker.vue'
import Icon from './Icon.vue'

const pickerOpen = ref(false)
const editorEl = ref(null)
const childNotes = computed(() => {
  if (!state.note) return []
  return state.flat
    .filter((n) => n.parent_id === state.note.id && !n.board_only)
    .sort((a, b) =>
      (a.title || '').localeCompare(b.title || '', 'zh-Hans-CN')
    )
})
let vditor = null
let ready = false
let renderedId = null
let pending = null
let saving = null

function markDirty() {
  if (!state.note) return
  pending = { id: state.note.id, title: state.note.title, content: state.note.content }
  state.saveState = '未保存'
}

async function saveNow() {
  if (!state.note) return
  syncFromEditor()
  if (saving) {
    const current = saving
    const ok = await current
    if (saving === current) saving = null
    if (!ok) return
  }
  if (!pending) {
    pending = { id: state.note.id, title: state.note.title, content: state.note.content }
  }
  await flush()
}

async function flush() {
  if (saving) return true
  if (!pending) return true
  const p = pending
  pending = null
  state.saveState = '保存中…'
  saving = (async () => {
    try {
      const saved = await persistNote(p)
      if (!pending && p.id === state.note?.id) {
        state.note.content = saved
        if (ready && vditor && vditor.getValue() !== saved) vditor.setValue(saved)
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

function onInput() {
  syncFromEditor()
}

function withNewline(value) {
  return value && !value.endsWith('\n') ? `${value}\n` : value
}

function syncFromEditor() {
  if (!ready || !vditor || !state.note || state.note.id !== renderedId) return
  const value = withNewline(vditor.getValue())
  if (value === state.note.content) return
  state.note.content = value
  markDirty()
}

function onNativeInput() {
  syncFromEditor()
}

function hasPendingChanges() {
  if (ready && vditor && state.note) {
    try {
      if (withNewline(vditor.getValue()) !== state.note.content) return true
    } catch {}
  }
  return !!pending || !!saving
}

function discardPending() {
  if (ready && vditor && state.note) {
    // 让编辑器内容和内存状态对齐，随后的卸载/切换就不会再把这份内容写回。
    state.note.content = withNewline(vditor.getValue())
  }
  pending = null
  if (!saving) state.saveState = '已保存'
}

function loadValue() {
  if (!ready || !vditor) return
  vditor.setValue(state.note?.content || '', true)
  renderedId = state.note?.id ?? null
  if (!pending && !saving) state.saveState = '已保存'
}

function linkToken(n) {
  const title = (n.title || '未命名笔记').replace(/([\\\[\]*_`])/g, '\\$1')
  return `[${title}](note:${n.id})`
}

function insertLink(n) {
  const token = linkToken(n)
  if (ready && vditor) {
    vditor.insertValue(token)
    state.note.content = vditor.getValue()
  } else {
    state.note.content = (state.note.content || '') + token
  }
  pickerOpen.value = false
  markDirty()
}

function caretAt(x, y) {
  if (document.caretPositionFromPoint) {
    const p = document.caretPositionFromPoint(x, y)
    return p ? { node: p.offsetNode, offset: p.offset } : null
  }
  if (document.caretRangeFromPoint) {
    const r = document.caretRangeFromPoint(x, y)
    return r ? { node: r.startContainer, offset: r.startOffset } : null
  }
  return null
}

function exec(name) {
  const el = vditor?.vditor?.toolbar?.elements?.[name]
  el?.children?.[0]?.click()
  setTimeout(syncFromEditor, 0)
}

function onKey(e) {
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

function onEditorClick(e) {
  const a = e.target.closest?.('a')
  if (a) {
    const href = a.getAttribute('href') || ''
    const m = href.match(/note:(\d+)/)
    if (m) {
      e.preventDefault()
      e.stopPropagation()
      openNote(Number(m[1]))
      return
    }
    if (/^https?:\/\//i.test(href)) {
      e.preventDefault()
      e.stopPropagation()
      openExternalLink(href)
      return
    }
  }
  // IR 模式下链接是 data-type="a" 的节点；展开态用 Ctrl+点击打开
  const linkNode = e.target.closest?.('[data-type="a"]')
  if (linkNode && (e.ctrlKey || e.metaKey)) {
    const marker = linkNode.querySelector('.vditor-ir__marker--link')
    const m = (marker?.textContent || '').match(/note:(\d+)/)
    if (m) {
      e.preventDefault()
      e.stopPropagation()
      openNote(Number(m[1]))
      return
    }
  }
  if (!(e.ctrlKey || e.metaKey)) return
  const p = caretAt(e.clientX, e.clientY)
  if (!p || p.node.nodeType !== Node.TEXT_NODE) return
  const text = p.node.textContent || ''
  const re = /\[\[(\d+):[^\]]*\]\]/g
  let m
  while ((m = re.exec(text))) {
    if (p.offset >= m.index && p.offset <= m.index + m[0].length) {
      e.preventDefault()
      openNote(Number(m[1]))
      return
    }
  }
}

onMounted(() => {
  setFlusher(flushForClose, hasPendingChanges, discardPending)
  vditor = new Vditor(editorEl.value, {
    mode: 'ir',
    theme: 'dark',
    cdn: '/vditor',
    height: 'auto',
    toolbar: ['undo', 'redo', 'bold', 'italic', 'strike', 'list', 'ordered-list', 'quote', 'inline-code'],
    cache: { enable: false },
    link: {
      isOpen: false,
      click: (marker) => {
        const href = (marker?.textContent || '').trim()
        const m = href.match(/note:(\d+)/)
        if (m) {
          openNote(Number(m[1]))
        } else if (/^https?:\/\//i.test(href)) {
          openExternalLink(href)
        }
      }
    },
    value: state.note?.content || '',
    input: onInput,
    after: () => {
      ready = true
      loadValue()
      const hasBody = !!(state.note?.content || '').trim()
      // 空笔记不抢焦点，避免打开后立刻进入编辑状态。
      if (hasBody) vditor?.focus()
    }
  })
  window.addEventListener('keydown', onKey)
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
    if (pending && pending.id === state.note?.id) pending.title = title
  }
)

onBeforeUnmount(() => {
  window.removeEventListener('keydown', onKey)
  flushForClose().then((ok) => { if (ok) clearFlusher(flushForClose) })
  vditor?.destroy()
  vditor = null
  ready = false
})
</script>

<template>
  <div class="editor" v-if="state.note">
    <div class="editor-head">
      <input
        class="title-input"
        v-model="state.note.title"
        @input="markDirty"
        placeholder="未命名笔记"
        aria-label="笔记标题"
      />
      <div class="editor-tools">
        <button class="icon-btn" title="撤销" aria-label="撤销" @mousedown.prevent @click="exec('undo')">
          <Icon name="undo" :size="16" />
        </button>
        <button class="icon-btn" title="重做" aria-label="重做" @mousedown.prevent @click="exec('redo')">
          <Icon name="redo" :size="16" />
        </button>
        <span class="tool-sep"></span>
        <button class="icon-btn" title="粗体" aria-label="粗体" @mousedown.prevent @click="exec('bold')">
          <Icon name="bold" :size="16" />
        </button>
        <button class="icon-btn" title="斜体" aria-label="斜体" @mousedown.prevent @click="exec('italic')">
          <Icon name="italic" :size="16" />
        </button>
        <button class="icon-btn" title="删除线" aria-label="删除线" @mousedown.prevent @click="exec('strike')">
          <Icon name="strike" :size="16" />
        </button>
        <span class="tool-sep"></span>
        <button class="icon-btn" title="无序列表" aria-label="无序列表" @mousedown.prevent @click="exec('list')">
          <Icon name="list" :size="16" />
        </button>
        <button class="icon-btn" title="有序列表" aria-label="有序列表" @mousedown.prevent @click="exec('ordered-list')">
          <Icon name="ordered-list" :size="16" />
        </button>
        <button class="icon-btn" title="引用" aria-label="引用" @mousedown.prevent @click="exec('quote')">
          <Icon name="quote" :size="16" />
        </button>
        <button class="icon-btn" title="行内代码" aria-label="行内代码" @mousedown.prevent @click="exec('inline-code')">
          <Icon name="code" :size="16" />
        </button>
        <span class="tool-sep"></span>
        <button class="icon-btn" title="插入笔记链接" aria-label="插入笔记链接" @click="pickerOpen = true">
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
        >{{ state.saveState }}</span>
      </div>
    </div>

    <div class="editor-body" @click.self="focusEditorEnd">
      <div class="vditor-wrap" ref="editorEl" @input="onNativeInput" @click.capture="onEditorClick"></div>
      <div v-if="childNotes.length" class="child-notes">
        <button
          v-for="n in childNotes"
          :key="n.id"
          class="child-note"
          @click="openNote(n.id)"
        >
          <Icon name="note" :size="14" class="child-note-icon" />
          <span class="child-note-title">{{ n.title || '未命名笔记' }}</span>
          <Icon name="chevron-right" :size="13" class="child-note-arrow" />
        </button>
      </div>
    </div>

    <div class="backlinks" v-if="state.backlinks.length">
      <span>反向链接</span>
      <a
        v-for="b in state.backlinks"
        :key="b.id"
        href="#"
        @click.prevent="openNote(b.id)"
      >{{ b.title || '未命名笔记' }}</a>
    </div>

    <LinkPicker v-if="pickerOpen" @close="pickerOpen = false" @pick="insertLink" />
  </div>
</template>
