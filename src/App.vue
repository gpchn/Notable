<script setup>
import { computed, onBeforeUnmount, onMounted, ref } from 'vue'
import { getCurrentWindow } from '@tauri-apps/api/window'
import {
  state,
  init,
  openNote,
  newNote,
  moveNote,
  removeNote,
  closeTab,
  refreshTree,
  refreshBoards,
  loadBoard,
  emptyTrash,
  restoreTrash,
  deleteForever
} from './store'
import * as api from './lib/api'
import Icon from './components/Icon.vue'
import TreeItem from './components/TreeItem.vue'
import NoteEditor from './components/NoteEditor.vue'
import BoardView from './components/BoardView.vue'
import AiPanel from './components/AiPanel.vue'
import SettingsModal from './components/SettingsModal.vue'
import AppDialog from './components/AppDialog.vue'
import { confirmDialog, promptDialog } from './dialog'

const appWindow = getCurrentWindow()
const isMaximized = ref(false)
const settingsOpen = ref(false)
const sidebarOpen = ref(true)
const savedWidth = Number(localStorage.getItem('notable.sidebarWidth'))
const sidebarWidth = ref(Number.isFinite(savedWidth) && savedWidth >= 200 ? savedWidth : 300)
const menu = ref(null)
let resizeStartX = 0
let resizeStartWidth = 0
const searchQ = ref('')
const hits = ref([])
const trashQuery = ref('')
let searchTimer = null

function ancestorsOf(id) {
  const out = []
  let cur = state.flat.find((n) => n.id === id)
  cur = cur?.parent_id != null ? state.flat.find((n) => n.id === cur.parent_id) : null
  while (cur) {
    out.push(cur.title || '未命名笔记')
    cur = cur.parent_id != null ? state.flat.find((n) => n.id === cur.parent_id) : null
  }
  return out // 最近的父级在前
}

const tabs = computed(() => {
  const list = state.openTabs.map((id) => {
    const meta = state.flat.find((n) => n.id === id)
    return {
      id,
      title: meta?.title ?? (state.note?.id === id ? state.note.title : ''),
      dir: []
    }
  })
  const groups = new Map()
  for (const t of list) {
    const key = t.title || ''
    if (!groups.has(key)) groups.set(key, [])
    groups.get(key).push(t)
  }
  for (const group of groups.values()) {
    if (group.length < 2) continue
    const chains = group.map((t) => ancestorsOf(t.id))
    const depth = Math.max(0, ...chains.map((c) => c.length))
    let need = 0
    for (let d = 1; d <= depth; d++) {
      const sigs = chains.map((c) => c.slice(0, d).join('\u0000'))
      if (new Set(sigs).size === chains.length) {
        need = d
        break
      }
      need = d
    }
    const ambiguous = new Set(chains.map((c) => c.join('\u0000'))).size !== chains.length
    group.forEach((t, i) => {
      const dir = chains[i].slice(0, need).reverse()
      // 同父同名的极端情况，再加编号兜底
      t.dir = ambiguous ? [...dir, `#${t.id}`] : dir
    })
  }
  return list
})

const filteredTrash = computed(() => {
  const q = trashQuery.value.trim().toLowerCase()
  if (!q) return state.trash
  return state.trash.filter((t) => (t.title || '').toLowerCase().includes(q))
})

function onSearch() {
  clearTimeout(searchTimer)
  const q = searchQ.value.trim()
  if (!q) {
    hits.value = []
    return
  }
  searchTimer = setTimeout(async () => {
    hits.value = await api.searchNotes(q)
  }, 200)
}

async function pickHit(id) {
  await openNote(id, true)
}

async function addChild(id) {
  await newNote(id)
}

async function onTreeDrop(e) {
  const id = Number(e.dataTransfer.getData('text/x-notable-note'))
  if (id) await moveNote(id, null)
}

async function remove(id) {
  const ok = await confirmDialog({
    title: '删除笔记',
    message: '这篇笔记及其所有子笔记会一起移入回收站。',
    confirmText: '移入回收站',
    danger: true
  })
  if (ok) await removeNote(id)
}

async function clearTrash() {
  const ok = await confirmDialog({
    title: '清空回收站',
    message: '回收站里的所有笔记将被永久删除，无法恢复。',
    confirmText: '清空',
    danger: true
  })
  if (!ok) return
  await emptyTrash()
}

async function restoreTrashItem(id) {
  await restoreTrash(id)
}

async function deleteTrashItem(id) {
  const ok = await confirmDialog({
    title: '永久删除',
    message: '这棵笔记树将被永久删除，无法恢复。',
    confirmText: '永久删除',
    danger: true
  })
  if (ok) await deleteForever(id)
}

async function refreshMaximized() {
  try {
    isMaximized.value = await appWindow.isMaximized()
  } catch {}
}

async function minimizeWindow() {
  try {
    await appWindow.minimize()
  } catch {}
}

async function toggleMaximize() {
  try {
    await appWindow.toggleMaximize()
  } catch {}
}

async function closeWindow() {
  try {
    await appWindow.close()
  } catch {}
}

function clampSidebarWidth(w) {
  const max = Math.max(240, Math.min(560, window.innerWidth - 420))
  return Math.min(max, Math.max(200, w))
}

function startResize(e) {
  if (!sidebarOpen.value) return
  e.preventDefault()
  resizeStartX = e.clientX
  resizeStartWidth = sidebarWidth.value
  window.addEventListener('pointermove', onResize)
  window.addEventListener('pointerup', stopResize)
  document.body.style.cursor = 'col-resize'
  document.body.style.userSelect = 'none'
}

function onResize(e) {
  sidebarWidth.value = clampSidebarWidth(resizeStartWidth + (e.clientX - resizeStartX))
}

function stopResize() {
  window.removeEventListener('pointermove', onResize)
  window.removeEventListener('pointerup', stopResize)
  document.body.style.cursor = ''
  document.body.style.userSelect = ''
  localStorage.setItem('notable.sidebarWidth', String(sidebarWidth.value))
}

function nudge(step) {
  sidebarWidth.value = clampSidebarWidth(sidebarWidth.value + step)
  localStorage.setItem('notable.sidebarWidth', String(sidebarWidth.value))
}

async function setView(v) {
  // 再点当前活动按钮 = 收起/展开左栏
  if (state.view === v) {
    sidebarOpen.value = !sidebarOpen.value
    return
  }
  state.view = v
  sidebarOpen.value = true
  if (v === 'search' || v === 'ai') {
    state.mode = 'notes'
    return
  }
  if (v === 'trash') {
    state.mode = 'notes'
    await refreshTree()
    return
  }
  state.mode = v
  if (v === 'boards') {
    await refreshBoards()
    if (!state.boardId && state.boards.length) state.boardId = state.boards[0].id
    if (state.boardId) await loadBoard(state.boardId)
  } else if (v === 'notes' && !state.note && state.openTabs.length) {
    await openNote(state.openTabs[state.openTabs.length - 1], true)
  }
}

async function openBoard(id) {
  state.boardId = id
  await loadBoard(id)
  state.view = 'boards'
  state.mode = 'boards'
}

async function addBoard() {
  const name = await promptDialog({
    title: '新建看板',
    value: '新看板',
    placeholder: '看板名称'
  })
  if (!name) return
  const id = await api.createBoard(name)
  await refreshBoards()
  await openBoard(id)
}

async function addColumn() {
  if (!state.boardId) return
  const name = await promptDialog({ title: '新建列', value: '新列', placeholder: '列名称' })
  if (!name) return
  await api.createColumn(state.boardId, name)
  await loadBoard(state.boardId)
}

function openMenu(e, id) {
  menu.value = { id, x: e.clientX, y: e.clientY }
}

function startRename(id) {
  const meta = state.flat.find((n) => n.id === id)
  state.renameDraft = meta?.title || ''
  state.renamingId = id
  menu.value = null
}

function menuNewChild() {
  const id = menu.value?.id
  menu.value = null
  if (id != null) newNote(id)
}

function menuDelete() {
  const id = menu.value?.id
  menu.value = null
  if (id != null) remove(id)
}

function onKeydown(e) {
  if (e.ctrlKey && !e.shiftKey && !e.altKey && e.key.toLowerCase() === 'b') {
    e.preventDefault()
    sidebarOpen.value = !sidebarOpen.value
    return
  }
  if (e.ctrlKey && !e.shiftKey && !e.altKey && e.key.toLowerCase() === 'j') {
    e.preventDefault()
    setView('ai')
  }
}

onMounted(async () => {
  await init()
  refreshMaximized()
  window.addEventListener('resize', refreshMaximized)
  window.addEventListener('keydown', onKeydown)
})

onBeforeUnmount(() => {
  window.removeEventListener('resize', refreshMaximized)
  window.removeEventListener('keydown', onKeydown)
})
</script>

<template>
  <div class="app">
    <div class="window-controls-overlay">
      <div class="window-controls">
        <button class="window-btn" title="最小化" aria-label="最小化" @click="minimizeWindow">
          <Icon name="minimize" :size="14" />
        </button>
        <button
          class="window-btn"
          title="最大化 / 还原"
          aria-label="最大化或还原"
          @click="toggleMaximize"
        >
          <Icon :name="isMaximized ? 'restore-window' : 'maximize'" :size="14" />
        </button>
        <button class="window-btn close" title="关闭" aria-label="关闭" @click="closeWindow">
          <Icon name="x" :size="15" />
        </button>
      </div>
    </div>

    <div class="workspace">
      <nav class="activity-bar" aria-label="主导航">
        <button
          class="activity-btn"
          :class="{ active: state.view === 'notes' }"
          :aria-pressed="state.view === 'notes'"
          title="笔记"
          aria-label="笔记"
          @click="setView('notes')"
        >
          <Icon name="note" :size="19" />
        </button>
        <button
          class="activity-btn"
          :class="{ active: state.view === 'boards' }"
          :aria-pressed="state.view === 'boards'"
          title="看板"
          aria-label="看板"
          @click="setView('boards')"
        >
          <Icon name="board" :size="19" />
        </button>
        <button
          class="activity-btn"
          :class="{ active: state.view === 'search' }"
          :aria-pressed="state.view === 'search'"
          title="搜索"
          aria-label="搜索"
          @click="setView('search')"
        >
          <Icon name="search" :size="19" />
        </button>
        <button
          class="activity-btn"
          :class="{ active: state.view === 'trash' }"
          :aria-pressed="state.view === 'trash'"
          title="回收站"
          aria-label="回收站"
          @click="setView('trash')"
        >
          <Icon name="trash" :size="19" />
        </button>
        <button
          class="activity-btn"
          :class="{ active: state.view === 'ai' }"
          :aria-pressed="state.view === 'ai'"
          title="AI 助手"
          aria-label="AI 助手"
          @click="setView('ai')"
        >
          <Icon name="sparkles" :size="19" />
        </button>
        <div class="activity-spacer"></div>
        <button class="activity-btn" title="AI 设置" aria-label="AI 设置" @click="settingsOpen = true">
          <Icon name="settings" :size="19" />
        </button>
      </nav>

      <aside
        class="sidebar"
        :class="{ collapsed: !sidebarOpen }"
        :inert="!sidebarOpen"
        :style="sidebarOpen ? { width: sidebarWidth + 'px', flexBasis: sidebarWidth + 'px' } : null"
      >
        <template v-if="state.view === 'notes'">
          <div class="side-head notes-head" data-tauri-drag-region>
            <span>笔记树</span>
            <span class="side-head-actions">
              <button class="icon-btn" title="新建笔记" aria-label="新建笔记" @click="newNote(null)">
                <Icon name="plus" :size="14" />
              </button>
            </span>
          </div>
          <div
            class="tree"
            role="tree"
            aria-label="笔记"
            @dragover.prevent
            @drop.prevent="onTreeDrop"
          >
            <TreeItem
              v-for="n in state.tree"
              :key="n.id"
              :node="n"
              :level="0"
              @select="openNote"
              @add-child="addChild"
              @remove="remove"
              @move="moveNote"
              @context="openMenu"
              @rename="startRename"
            />
          </div>
        </template>

        <template v-else-if="state.view === 'search'">
          <div class="side-head" data-tauri-drag-region>
            <span>搜索</span>
          </div>
          <div class="search-wrap">
            <div class="input-icon">
              <Icon name="search" :size="15" class="icon" />
              <input v-model="searchQ" @input="onSearch" placeholder="搜索笔记…" aria-label="搜索笔记" />
            </div>
          </div>
          <div class="search-results">
            <div v-if="searchQ.trim() && !hits.length" class="side-muted">没有匹配</div>
            <button v-for="h in hits" :key="h.id" class="search-hit" @click="pickHit(h.id)">
              <Icon name="note" :size="13" />
              <span class="hit-main">
                <span class="hit-title">{{ h.title || '未命名笔记' }}</span>
                <span class="hit-snippet">{{ (h.content || '').slice(0, 50) }}</span>
              </span>
            </button>
          </div>
        </template>

        <template v-else-if="state.view === 'boards'">
          <div class="side-head" data-tauri-drag-region>
            <span>看板</span>
            <span class="side-head-actions">
              <button class="icon-btn" title="新建看板" aria-label="新建看板" @click="addBoard">
                <Icon name="plus" :size="14" />
              </button>
            </span>
          </div>
          <div class="board-list">
            <div v-if="!state.boards.length" class="side-muted">还没有看板</div>
            <button
              v-for="b in state.boards"
              :key="b.id"
              class="board-item"
              :class="{ active: b.id === state.boardId }"
              @click="openBoard(b.id)"
            >
              <Icon name="board" :size="13" /> {{ b.name }}
            </button>
          </div>
        </template>

        <template v-else-if="state.view === 'trash'">
          <div class="side-head" data-tauri-drag-region>
            <span>回收站</span>
            <span class="side-head-actions">
              <button
                class="clear-trash"
                title="清空回收站"
                :disabled="!state.trash.length"
                @click="clearTrash"
              >
                <Icon name="trash" :size="14" /> 清空回收站
              </button>
            </span>
          </div>
          <div class="search-wrap">
            <div class="input-icon">
              <Icon name="search" :size="15" class="icon" />
              <input
                v-model="trashQuery"
                placeholder="搜索回收站…"
                aria-label="搜索回收站"
              />
            </div>
          </div>
          <div class="trash-side-list">
            <div v-if="!filteredTrash.length" class="side-muted">
              {{ trashQuery.trim() ? '没有匹配' : '回收站是空的' }}
            </div>
            <div v-for="t in filteredTrash" :key="t.id" class="trash-side-row">
              <span>{{ t.title || '未命名笔记' }}</span>
              <button
                class="icon-btn"
                title="还原"
                aria-label="还原"
                @click="restoreTrashItem(t.id)"
              >
                <Icon name="restore" :size="14" />
              </button>
              <button
                class="icon-btn"
                title="永久删除"
                aria-label="永久删除"
                @click="deleteTrashItem(t.id)"
              >
                <Icon name="trash" :size="14" />
              </button>
            </div>
          </div>
        </template>

        <div v-show="state.view === 'ai'" class="ai-view-wrap">
          <AiPanel />
        </div>
      </aside>

      <div
        v-if="sidebarOpen"
        class="sidebar-resizer"
        role="separator"
        aria-orientation="vertical"
        aria-label="调整侧栏宽度"
        :aria-valuenow="sidebarWidth"
        aria-valuemin="200"
        aria-valuemax="560"
        tabindex="0"
        @pointerdown="startResize"
        @keydown.left.prevent="nudge(-16)"
        @keydown.right.prevent="nudge(16)"
      ></div>

      <main class="main" :class="{ 'with-resizer': sidebarOpen }">
        <div v-if="state.view !== 'boards'" class="editor-bar">
          <div class="tabs" data-tauri-drag-region>
            <div
              v-for="t in tabs"
              :key="t.id"
              class="tab"
              :class="{ active: t.id === state.currentId }"
              @click="openNote(t.id, true)"
            >
              <Icon name="note" :size="13" />
              <span v-if="t.dir.length" class="tab-dir" :title="t.dir.join(' / ')">{{ t.dir.join(' / ') }} /</span>
              <span class="tab-title">{{ t.title || '未命名笔记' }}</span>
              <span
                v-if="t.id === state.currentId && (state.saveState === '保存中…' || state.saveState === '未保存')"
                class="tab-dot"
              ></span>
              <button class="tab-close" aria-label="关闭标签页" @click.stop="closeTab(t.id)">
                <Icon name="x" :size="12" />
              </button>
            </div>
            <button class="tab-new" title="新建笔记" aria-label="新建笔记" @click="newNote(null)">
              <Icon name="plus" :size="14" />
            </button>
          </div>
        </div>

        <div
          v-else-if="state.view === 'boards'"
          class="editor-bar board-toolbar"
          data-tauri-drag-region
        >
          <button class="board-add-column" title="新建列" @click="addColumn">
            <Icon name="plus" :size="14" /> 新列
          </button>
        </div>

        <NoteEditor v-if="state.mode === 'notes' && state.note" />
        <div v-else-if="state.mode === 'notes'" class="empty">
          <div class="empty-icon"><Icon name="note" :size="26" /></div>
          <p>选择左侧的笔记，或新建一篇开始写。</p>
          <button class="primary" @click="newNote(null)">
            <Icon name="plus" :size="15" /> 新建笔记
          </button>
        </div>
        <BoardView v-if="state.mode === 'boards'" />
      </main>
    </div>

    <div
      v-if="menu"
      class="context-backdrop"
      @click="menu = null"
      @contextmenu.prevent="menu = null"
    ></div>
    <div
      v-if="menu"
      class="context-menu"
      :style="{ left: menu.x + 'px', top: menu.y + 'px' }"
    >
      <button @click="startRename(menu.id)">重命名</button>
      <button @click="menuNewChild">新建子笔记</button>
      <button class="danger" @click="menuDelete">删除</button>
    </div>

    <SettingsModal v-if="settingsOpen" @close="settingsOpen = false" />
    <AppDialog />
  </div>
</template>
