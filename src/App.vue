<script setup>
import { computed, nextTick, onBeforeUnmount, onMounted, ref, watch } from 'vue'
import { getCurrentWindow } from '@tauri-apps/api/window'
import { PhysicalPosition, PhysicalSize } from '@tauri-apps/api/dpi'
import {
  state,
  init,
  openNote,
  newNote,
  moveNote,
  removeNote,
  removeNotes,
  setBatchMode,
  toggleSelected,
  setBoardBatchMode,
  setSidebarBoardBatchMode,
  toggleSidebarSelected,
  removeBoardSelection,
  createBoardNote,
  removeBoardColumn,
  startColumnRename,
  commitColumnRename,
  cancelColumnRename,
  deleteBoardContents,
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
import { confirmDialog, promptDialog, alertDialog, saveChoiceDialog } from './dialog'
import { flushPending, hasPendingChanges, discardPending } from './lib/saveBridge'

const appWindow = getCurrentWindow()
const isMaximized = ref(false)
const settingsOpen = ref(false)
const sidebarOpen = ref(true)
const savedWidth = Number(localStorage.getItem('notable.sidebarWidth'))
const sidebarWidth = ref(Number.isFinite(savedWidth) && savedWidth >= 200 ? savedWidth : 300)
const menu = ref(null)
const colMenu = ref(null)
const tabsEl = ref(null)
let unlistenClose = null
let unlistenResize = null
let unlistenMove = null
let geometryTimer = null
let closeConfirmed = false
let closeDiscard = false
let resizeStartX = 0
let resizeStartWidth = 0
const searchQ = ref('')
const hits = ref([])
const searchError = ref('')
const trashQuery = ref('')
let searchTimer = null
let searchSeq = 0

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
      title: state.note?.id === id ? state.note.title : meta?.title ?? '',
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

const activeNoteIds = computed(() => new Set(state.flat.map((n) => n.id)))

const filteredTrash = computed(() => {
  const q = trashQuery.value.trim().toLowerCase()
  if (!q) return state.trash
  return state.trash.filter((t) => (t.title || '').toLowerCase().includes(q))
})

const sidebarBoardSelectionCount = computed(
  () =>
    state.selectedSidebarBoardIds.length +
    state.selectedSidebarColumnIds.length +
    state.selectedSidebarCardIds.length
)

watch(
  () => state.currentId,
  async () => {
    await nextTick()
    tabsEl.value?.querySelector('.tab.active')?.scrollIntoView({ block: 'nearest', inline: 'nearest' })
  }
)

function onTabsWheel(e) {
  if (Math.abs(e.deltaY) <= Math.abs(e.deltaX)) return
  e.currentTarget.scrollLeft += e.deltaY
  e.preventDefault()
}

function toggleBoard(id) {
  state.expandedBoards[id] = !state.expandedBoards[id]
}

function toggleColumn(id) {
  state.expandedBoardColumns[id] = state.expandedBoardColumns[id] === false
}

function boardCards(boardId, columnId) {
  const data = state.boardDetails[boardId]
  if (!data) return []
  return data.cards.filter((c) => c.column_id === columnId && activeNoteIds.value.has(c.note_id))
}

function onSidebarCardDragStart(e, card) {
  if (state.sidebarBoardBatchMode) {
    e.preventDefault()
    return
  }
  e.dataTransfer.setData('text/x-notable-card', String(card.id))
  e.dataTransfer.effectAllowed = 'move'
}

function onSidebarBoardClick(id) {
  if (state.sidebarBoardBatchMode) {
    toggleSidebarSelected('board', id)
    return
  }
  openBoard(id)
}

function onSidebarColumnClick(boardId, columnId) {
  if (state.sidebarBoardBatchMode) {
    toggleSidebarSelected('column', columnId)
    return
  }
  focusBoardColumn(boardId, columnId)
}

function onSidebarCardClick(boardId, card) {
  if (state.sidebarBoardBatchMode) {
    toggleSidebarSelected('card', card.id)
    return
  }
  openBoardNote(boardId, card.note_id)
}

async function dropCardOnColumn(e, boardId, columnId) {
  if (state.sidebarBoardBatchMode) return
  const id = Number(e.dataTransfer.getData('text/x-notable-card'))
  if (!id) return
  const card = Object.values(state.boardDetails)
    .flatMap((d) => d.cards)
    .find((c) => c.id === id)
  if (card?.column_id === columnId) return
  await api.moveCard(id, columnId, null)
  await refreshBoards()
  if (state.boardId) await loadBoard(state.boardId)
}

async function openBoardNote(boardId, id) {
  setBoardBatchMode(false)
  state.boardId = boardId
  await loadBoard(boardId)
  await openNote(id, true)
}

function onSearch() {
  clearTimeout(searchTimer)
  const q = searchQ.value.trim()
  searchError.value = ''
  if (!q) {
    searchSeq++
    hits.value = []
    return
  }
  const seq = ++searchSeq
  searchTimer = setTimeout(async () => {
    try {
      const res = await api.searchNotes(q)
      if (seq === searchSeq) hits.value = res
    } catch (e) {
      if (seq === searchSeq) {
        hits.value = []
        searchError.value = String(e)
      }
    }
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

function onTreeSelect(id) {
  if (state.batchMode) toggleSelected(id)
  else openNote(id)
}

function enterBatch() {
  menu.value = null
  state.renamingId = null
  setBatchMode(true)
}

function exitBatch() {
  setBatchMode(false)
}

async function batchRemove() {
  if (!state.selectedIds.length) return
  const ok = await confirmDialog({
    title: '批量删除',
    message: `选中的 ${state.selectedIds.length} 项及其所有子笔记会一起移入回收站。`,
    confirmText: '移入回收站',
    danger: true
  })
  if (!ok) return
  if (await removeNotes([...state.selectedIds])) exitBatch()
}

function toggleBoardBatch() {
  setBoardBatchMode(!state.boardBatchMode)
}

function exitBoardBatch() {
  setBoardBatchMode(false)
}

function enterSidebarBoardBatch() {
  menu.value = null
  colMenu.value = null
  state.renamingColumnId = null
  setSidebarBoardBatchMode(true)
}

function exitSidebarBoardBatch() {
  setSidebarBoardBatchMode(false)
}

async function removeCards(cardIds) {
  const ok = await confirmDialog({
    title: '批量移除卡片',
    message: `选中的 ${cardIds.length} 张卡片会从看板移除，笔记本身不会删除。`,
    confirmText: '移除',
    danger: true
  })
  if (!ok) return
  try {
    for (const id of cardIds) await api.deleteCard(id)
  } catch (e) {
    await alertDialog({ title: '移除失败', message: String(e) })
  }
  setBoardBatchMode(false)
  setSidebarBoardBatchMode(false)
  await refreshBoards()
  if (state.boardId) await loadBoard(state.boardId)
  await refreshTree()
}

async function batchRemoveCards() {
  if (!state.selectedCardIds.length) return
  await removeCards([...state.selectedCardIds])
}

async function batchRemoveSidebarCards() {
  if (!sidebarBoardSelectionCount.value) return
  const boardIds = [...state.selectedSidebarBoardIds]
  const columnIds = [...state.selectedSidebarColumnIds]
  const cardIds = [...state.selectedSidebarCardIds]
  const hasContainer = boardIds.length > 0 || columnIds.length > 0
  const ok = await confirmDialog({
    title: hasContainer ? '批量移除' : '批量移除卡片',
    message: hasContainer
      ? `选中的 ${sidebarBoardSelectionCount.value} 项将被移除；看板或列中的笔记会一起移入回收站，单独的卡片只从看板移除。`
      : `选中的 ${cardIds.length} 张卡片会从看板移除，笔记本身不会删除。`,
    confirmText: '移除',
    danger: true
  })
  if (!ok) return
  if (await removeBoardSelection(boardIds, columnIds, cardIds)) exitSidebarBoardBatch()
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

async function restoreWindow() {
  let saved = null
  try {
    saved = JSON.parse(localStorage.getItem('notable.window') || 'null')
  } catch {}
  if (!saved) return
  try {
    if (saved.w && saved.h) await appWindow.setSize(new PhysicalSize(saved.w, saved.h))
    if (saved.x != null && saved.y != null) {
      await appWindow.setPosition(new PhysicalPosition(saved.x, saved.y))
    }
  } catch {}
}

function scheduleGeometrySave() {
  clearTimeout(geometryTimer)
  geometryTimer = setTimeout(async () => {
    try {
      if (await appWindow.isMaximized()) return
      const size = await appWindow.innerSize()
      const pos = await appWindow.outerPosition()
      localStorage.setItem(
        'notable.window',
        JSON.stringify({ w: size.width, h: size.height, x: pos.x, y: pos.y })
      )
    } catch {}
  }, 300)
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
    if (hasPendingChanges()) {
      const choice = await saveChoiceDialog()
      if (!choice || choice === 'cancel') return
      if (choice === 'save' && !(await flushPending())) return
      if (choice === 'discard') {
        discardPending()
        closeDiscard = true
      }
    } else if (!(await flushPending())) {
      return
    }
    closeConfirmed = true
    await appWindow.close()
  } catch {
    closeConfirmed = false
    closeDiscard = false
  }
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
  try {
    e.currentTarget.setPointerCapture(e.pointerId)
  } catch {}
  window.addEventListener('pointermove', onResize)
  window.addEventListener('pointerup', stopResize)
  window.addEventListener('pointercancel', stopResize)
  window.addEventListener('blur', stopResize)
  document.body.style.cursor = 'col-resize'
  document.body.style.userSelect = 'none'
}

function onResize(e) {
  sidebarWidth.value = clampSidebarWidth(resizeStartWidth + (e.clientX - resizeStartX))
}

function stopResize() {
  window.removeEventListener('pointermove', onResize)
  window.removeEventListener('pointerup', stopResize)
  window.removeEventListener('pointercancel', stopResize)
  window.removeEventListener('blur', stopResize)
  document.body.style.cursor = ''
  document.body.style.userSelect = ''
  localStorage.setItem('notable.sidebarWidth', String(sidebarWidth.value))
}

function nudge(step) {
  sidebarWidth.value = clampSidebarWidth(sidebarWidth.value + step)
  localStorage.setItem('notable.sidebarWidth', String(sidebarWidth.value))
}

async function setView(v) {
  // 切到看板会卸载编辑器，先把当前笔记写盘；失败就留在原处。
  if (v === 'boards' && state.mode !== 'boards' && !(await flushPending())) return
  // 在“看板里的笔记”编辑状态下，再点看板应回到看板，而不是折叠侧栏。
  if (state.view === v) {
    if (v === 'boards' && state.mode !== 'boards') {
      state.mode = 'boards'
      if (state.boardId) {
        state.expandedBoards[state.boardId] = true
        await loadBoard(state.boardId)
      }
      return
    }
    sidebarOpen.value = !sidebarOpen.value
    return
  }
  if (state.batchMode) setBatchMode(false)
  if (state.boardBatchMode) setBoardBatchMode(false)
  if (state.sidebarBoardBatchMode) setSidebarBoardBatchMode(false)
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
  if (v === 'boards') {
    await refreshBoards()
    if (!state.boardId && state.boards.length) state.boardId = state.boards[0].id
    if (state.boardId) {
      state.expandedBoards[state.boardId] = true
      await loadBoard(state.boardId)
    }
    state.mode = 'boards'
    return
  }
  state.mode = v
  if (v === 'notes' && !state.note && state.openTabs.length) {
    await openNote(state.openTabs[state.openTabs.length - 1], true)
  }
}

async function openBoard(id) {
  // 从“看板里的笔记”切回看板会卸载编辑器，先落盘。
  if (state.mode !== 'boards' && !(await flushPending())) return
  state.boardId = id
  state.expandedBoards[id] = true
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

async function renameBoard(b) {
  const name = await promptDialog({
    title: '重命名看板',
    value: b.name,
    placeholder: '看板名称'
  })
  if (!name || name === b.name) return
  await api.renameBoard(b.id, name)
  await refreshBoards()
}

async function removeBoard(b) {
  const ok = await confirmDialog({
    title: '删除看板',
    message: '看板里的列、卡片和笔记会一起移入回收站。',
    confirmText: '删除',
    danger: true
  })
  if (!ok) return
  if (!(await deleteBoardContents(b.id))) return
  if (state.boardId === b.id) {
    setBoardBatchMode(false)
    state.boardId = null
    state.boardData = null
  }
  await refreshBoards()
  await refreshTree()
  if (state.boardId) await loadBoard(state.boardId)
}

async function removeBoardNote(noteId) {
  await remove(noteId)
  if (state.boardId) await loadBoard(state.boardId)
}

function openMenu(e, id) {
  if (state.batchMode) return
  colMenu.value = null
  const width = 160
  const height = 104
  menu.value = {
    id,
    x: Math.max(0, Math.min(e.clientX, window.innerWidth - width)),
    y: Math.max(0, Math.min(e.clientY, window.innerHeight - height))
  }
}

function openColumnMenu(col, e, surface = 'sidebar') {
  if (state.sidebarBoardBatchMode) return
  menu.value = null
  const width = 160
  const height = 80
  colMenu.value = {
    col,
    surface,
    x: Math.max(0, Math.min(e.clientX, window.innerWidth - width)),
    y: Math.max(0, Math.min(e.clientY, window.innerHeight - height))
  }
}

watch(
  () => state.renamingColumnId,
  async (id) => {
    if (id == null) return
    await nextTick()
    const el = document.querySelector('.col-rename')
    el?.focus()
    el?.select()
  }
)

function onColumnKey(e, col) {
  if (e.key !== 'F2' || state.sidebarBoardBatchMode) return
  e.preventDefault()
  startColumnRename(col, 'sidebar')
}

function renameColumnFromMenu() {
  const col = colMenu.value?.col
  const surface = colMenu.value?.surface || 'sidebar'
  colMenu.value = null
  if (col) startColumnRename(col, surface)
}

async function deleteColumnFromMenu() {
  const id = colMenu.value?.col?.id
  colMenu.value = null
  if (id != null) await removeBoardColumn(id)
}

async function focusBoardColumn(boardId, columnId) {
  if (state.boardId !== boardId) {
    await openBoard(boardId)
  } else {
    state.view = 'boards'
    if (state.mode !== 'boards') state.mode = 'boards'
  }
  await nextTick()
  const el = document.querySelector(`.column[data-column-id="${columnId}"]`)
  el?.scrollIntoView({ behavior: 'smooth', block: 'nearest', inline: 'center' })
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
  if (e.defaultPrevented) return
  if (e.key === 'F11') {
    e.preventDefault()
    toggleFullscreen()
    return
  }
  if (e.key === 'Escape' && (menu.value || colMenu.value)) {
    menu.value = null
    colMenu.value = null
    return
  }
  const mod = e.ctrlKey && !e.shiftKey && !e.altKey && !e.isComposing
  if (mod && e.key.toLowerCase() === 'w') {
    e.preventDefault()
    menu.value = null
    if (document.querySelector('.modal-mask')) return
    if (state.mode === 'notes' && state.currentId != null) closeTab(state.currentId)
    return
  }
  if (mod && e.key.toLowerCase() === 't') {
    e.preventDefault()
    menu.value = null
    if (document.querySelector('.modal-mask')) return
    if (state.mode === 'boards') addBoard()
    else newNote(null)
    return
  }
  if (e.ctrlKey && !e.shiftKey && !e.altKey && e.key.toLowerCase() === 'b') {
    e.preventDefault()
    sidebarOpen.value = !sidebarOpen.value
  }
}

async function toggleFullscreen() {
  try {
    await appWindow.setFullscreen(!(await appWindow.isFullscreen()))
  } catch {}
}

onMounted(async () => {
  window.addEventListener('resize', refreshMaximized)
  window.addEventListener('keydown', onKeydown)
  try {
    unlistenClose = await appWindow.onCloseRequested(async (event) => {
      try {
        const discard = closeDiscard
        closeDiscard = false
        if (discard) {
          closeConfirmed = false
          return
        }
        const confirmed = closeConfirmed
        closeConfirmed = false
        if (!confirmed && hasPendingChanges()) {
          const choice = await saveChoiceDialog()
          if (!choice || choice === 'cancel') {
            event.preventDefault()
            return
          }
          if (choice === 'discard') {
            discardPending()
            return
          }
          if (choice === 'save' && !(await flushPending())) {
            event.preventDefault()
          }
          return
        }
        if (!(await flushPending())) event.preventDefault()
      } catch {
        event.preventDefault()
      }
    })
  } catch {}
  try {
    unlistenResize = await appWindow.onResized(scheduleGeometrySave)
    unlistenMove = await appWindow.onMoved(scheduleGeometrySave)
  } catch {}
  await restoreWindow()
  refreshMaximized()
  try {
    await init()
  } catch (e) {
    await alertDialog({ title: '启动失败', message: String(e) })
  }
})

onBeforeUnmount(() => {
  unlistenClose?.()
  unlistenResize?.()
  unlistenMove?.()
  clearTimeout(geometryTimer)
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
            <span>{{ state.batchMode ? '已选 ' + state.selectedIds.length + ' 项' : '笔记树' }}</span>
            <span class="side-head-actions">
              <template v-if="state.batchMode">
                <button
                  class="icon-btn"
                  title="移入回收站"
                  aria-label="移入回收站"
                  :disabled="!state.selectedIds.length"
                  @click="batchRemove"
                >
                  <Icon name="trash" :size="14" />
                </button>
                <button
                  class="icon-btn"
                  title="退出批量管理"
                  aria-label="退出批量管理"
                  @click="exitBatch"
                >
                  <Icon name="x" :size="14" />
                </button>
              </template>
              <template v-else>
                <button
                  class="icon-btn"
                  title="批量管理"
                  aria-label="批量管理"
                  @click="enterBatch"
                >
                  <Icon name="check-square" :size="14" />
                </button>
                <button class="icon-btn" title="新建笔记" aria-label="新建笔记" @click="newNote(null)">
                  <Icon name="plus" :size="14" />
                </button>
              </template>
            </span>
          </div>
          <div
            class="tree"
            role="tree"
            aria-label="笔记"
            :aria-multiselectable="state.batchMode"
            @dragover.prevent
            @drop.prevent="onTreeDrop"
          >
            <TreeItem
              v-for="n in state.tree"
              :key="n.id"
              :node="n"
              :level="0"
              @select="onTreeSelect"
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
            <div v-if="searchError" class="side-muted" :title="searchError">搜索失败</div>
            <div v-else-if="searchQ.trim() && !hits.length" class="search-empty">
              <Icon name="search" :size="22" />
              <span>没有匹配的笔记</span>
              <span class="search-empty-hint">试试其他关键词</span>
            </div>
            <button v-for="h in hits" :key="h.id" class="search-hit" @click="pickHit(h.id)">
              <span class="hit-main">
                <span class="hit-title">{{ h.title || '未命名笔记' }}</span>
                <span class="hit-snippet">{{ h.snippet }}</span>
              </span>
            </button>
          </div>
        </template>

        <template v-else-if="state.view === 'boards'">
          <div class="side-head" data-tauri-drag-region>
            <span>
              {{
                state.sidebarBoardBatchMode
                  ? '已选 ' + sidebarBoardSelectionCount + ' 项'
                  : '看板'
              }}
            </span>
            <span class="side-head-actions">
              <template v-if="state.sidebarBoardBatchMode">
                <button
                  class="icon-btn"
                  title="移除选中项"
                  aria-label="移除选中项"
                  :disabled="!sidebarBoardSelectionCount"
                  @click="batchRemoveSidebarCards"
                >
                  <Icon name="trash" :size="14" />
                </button>
                <button
                  class="icon-btn"
                  title="退出批量管理"
                  aria-label="退出批量管理"
                  @click="exitSidebarBoardBatch"
                >
                  <Icon name="x" :size="14" />
                </button>
              </template>
              <template v-else>
                <button
                  class="icon-btn"
                  title="批量管理"
                  aria-label="批量管理"
                  @click="enterSidebarBoardBatch"
                >
                  <Icon name="check-square" :size="14" />
                </button>
                <button class="icon-btn" title="新建看板" aria-label="新建看板" @click="addBoard">
                  <Icon name="plus" :size="14" />
                </button>
              </template>
            </span>
          </div>
          <div class="board-list">
            <div v-if="!state.boards.length" class="side-muted">还没有看板</div>
            <div v-for="b in state.boards" :key="b.id" class="board-entry">
              <div
                class="board-row"
                :class="{
                  active: b.id === state.boardId,
                  selected:
                    state.sidebarBoardBatchMode &&
                    state.selectedSidebarBoardIds.includes(b.id)
                }"
                @click="onSidebarBoardClick(b.id)"
              >
                <button
                  class="board-twisty"
                  :aria-label="state.expandedBoards[b.id] ? '收起看板' : '展开看板'"
                  @click.stop="toggleBoard(b.id)"
                >
                  <Icon
                    :name="state.expandedBoards[b.id] ? 'chevron-down' : 'chevron-right'"
                    :size="14"
                  />
                </button>
                <span
                  v-if="state.sidebarBoardBatchMode"
                  class="tree-check"
                  :class="{ on: state.selectedSidebarBoardIds.includes(b.id) }"
                  aria-hidden="true"
                >
                  <Icon
                    v-if="state.selectedSidebarBoardIds.includes(b.id)"
                    name="check"
                    :size="13"
                  />
                </span>
                <button class="board-item" type="button">{{ b.name }}</button>
                <span v-if="!state.sidebarBoardBatchMode" class="row-actions">
                  <button
                    title="重命名看板"
                    aria-label="重命名看板"
                    @click.stop="renameBoard(b)"
                  >
                    <Icon name="edit" :size="13" />
                  </button>
                  <button
                    title="删除看板"
                    aria-label="删除看板"
                    @click.stop="removeBoard(b)"
                  >
                    <Icon name="trash" :size="13" />
                  </button>
                </span>
              </div>
              <div v-if="state.expandedBoards[b.id]" class="board-children">
                <div
                  v-if="!state.boardDetails[b.id]?.columns?.length"
                  class="side-muted board-empty"
                >
                  还没有列
                </div>
                <template
                  v-for="col in state.boardDetails[b.id]?.columns || []"
                  :key="col.id"
                >
                  <div
                    class="board-col-row"
                    :class="{
                      selected:
                        state.sidebarBoardBatchMode &&
                        state.selectedSidebarColumnIds.includes(col.id)
                    }"
                    tabindex="0"
                    @click="onSidebarColumnClick(b.id, col.id)"
                    @keydown="onColumnKey($event, col)"
                    @contextmenu.prevent.stop="openColumnMenu(col, $event)"
                    @dragover.prevent
                    @drop.prevent="dropCardOnColumn($event, b.id, col.id)"
                  >
                    <button
                      class="board-twisty board-col-twisty"
                      :aria-label="
                        state.expandedBoardColumns[col.id] === false ? '展开列' : '收起列'
                      "
                      @click.stop="toggleColumn(col.id)"
                    >
                      <Icon
                        :name="
                          state.expandedBoardColumns[col.id] === false
                            ? 'chevron-right'
                            : 'chevron-down'
                        "
                        :size="14"
                      />
                    </button>
                    <span
                      v-if="state.sidebarBoardBatchMode"
                      class="tree-check"
                      :class="{ on: state.selectedSidebarColumnIds.includes(col.id) }"
                      aria-hidden="true"
                    >
                      <Icon
                        v-if="state.selectedSidebarColumnIds.includes(col.id)"
                        name="check"
                        :size="13"
                      />
                    </span>
                    <input
                      v-if="
                        state.renamingColumnId === col.id &&
                        state.renamingColumnSurface === 'sidebar'
                      "
                      class="col-rename board-col-name"
                      :value="state.renameColumnDraft"
                      @input="state.renameColumnDraft = $event.target.value"
                      @keydown.stop
                      @keydown.enter="commitColumnRename(col)"
                      @keydown.esc.prevent="cancelColumnRename"
                      @blur="commitColumnRename(col)"
                      @click.stop
                    />
                    <span v-else class="board-col-name">{{ col.name }}</span>
                    <span class="board-col-tail">
                      <span v-if="!state.sidebarBoardBatchMode" class="row-actions">
                        <button
                          title="在本列新建笔记"
                          aria-label="在本列新建笔记"
                          @click.stop="createBoardNote(col.id)"
                        >
                          <Icon name="plus" :size="13" />
                        </button>
                        <button
                          title="删除列"
                          aria-label="删除列"
                          @click.stop="removeBoardColumn(col.id)"
                        >
                          <Icon name="trash" :size="13" />
                        </button>
                      </span>
                      <span class="board-col-count">{{ boardCards(b.id, col.id).length }}</span>
                    </span>
                  </div>
                  <template v-if="state.expandedBoardColumns[col.id] !== false">
                    <div
                      class="board-cards"
                      @dragover.prevent
                      @drop.prevent="dropCardOnColumn($event, b.id, col.id)"
                    >
                      <div
                        v-for="card in boardCards(b.id, col.id)"
                        :key="card.id"
                        class="board-note-row"
                        :class="{
                          active: card.note_id === state.currentId,
                          selected:
                            state.sidebarBoardBatchMode &&
                            state.selectedSidebarCardIds.includes(card.id)
                        }"
                        :draggable="!state.sidebarBoardBatchMode"
                        @dragstart="onSidebarCardDragStart($event, card)"
                        @click="onSidebarCardClick(b.id, card)"
                      >
                        <span
                          v-if="state.sidebarBoardBatchMode"
                          class="tree-check"
                          :class="{ on: state.selectedSidebarCardIds.includes(card.id) }"
                          aria-hidden="true"
                        >
                          <Icon
                            v-if="state.selectedSidebarCardIds.includes(card.id)"
                            name="check"
                            :size="13"
                          />
                        </span>
                        <button class="board-note" type="button">
                          <span>{{ card.title || '未命名笔记' }}</span>
                        </button>
                        <span v-if="!state.sidebarBoardBatchMode" class="row-actions">
                          <button
                            title="在本列新建笔记"
                            aria-label="在本列新建笔记"
                            @click.stop="createBoardNote(col.id)"
                          >
                            <Icon name="plus" :size="13" />
                          </button>
                          <button
                            title="移入回收站"
                            aria-label="移入回收站"
                            @click.stop="removeBoardNote(card.note_id)"
                          >
                            <Icon name="trash" :size="13" />
                          </button>
                        </span>
                      </div>
                    </div>
                  </template>
                </template>
              </div>
            </div>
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
          <div v-if="state.trash.length" class="search-wrap">
            <div class="input-icon">
              <Icon name="search" :size="15" class="icon" />
              <input
                v-model="trashQuery"
                placeholder="搜索回收站…"
                aria-label="搜索回收站"
              />
            </div>
          </div>
          <div v-if="state.trash.length" class="trash-side-list">
            <div v-if="!filteredTrash.length" class="side-muted">没有匹配</div>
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
          <div v-else class="trash-empty">
            <div class="empty-icon"><Icon name="trash" :size="26" /></div>
            <p>回收站是空的</p>
            <span class="hint">删除的笔记会在这里保留，直到永久删除。</span>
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
        <div v-if="state.mode !== 'boards'" class="editor-bar">
          <div
            ref="tabsEl"
            class="tabs"
            @wheel="onTabsWheel"
          >
            <div
              v-for="t in tabs"
              :key="t.id"
              class="tab"
              :class="{ active: t.id === state.currentId }"
              @click="openNote(t.id, true)"
            >
              <span v-if="t.dir.length" class="tab-dir" :title="t.dir.join(' / ')">{{ t.dir.join(' / ') }} /</span>
              <span class="tab-title">{{ t.title || '未命名笔记' }}</span>
              <span
                v-if="t.id === state.currentId && state.saveState !== '已保存'"
                class="tab-dot"
              ></span>
              <button
                class="tab-close"
                title="关闭标签页 (Ctrl+W)"
                aria-label="关闭标签页"
                @click.stop="closeTab(t.id)"
              >
                <Icon name="x" :size="12" />
              </button>
            </div>
          </div>
          <button
            class="tab-new"
            title="新建笔记 (Ctrl+T)"
            aria-label="新建笔记"
            @click="newNote(null)"
          >
            <Icon name="plus" :size="14" />
          </button>
          <div class="tab-drag" data-tauri-drag-region></div>
        </div>

        <div
          v-else
          class="editor-bar board-toolbar"
          data-tauri-drag-region
        >
          <template v-if="state.boardId">
            <button class="board-add-column" title="新建列" @click="addColumn">
              <Icon name="plus" :size="14" /> 新列
            </button>
            <button
              class="icon-btn board-batch-toggle"
              :class="{ on: state.boardBatchMode }"
              :title="state.boardBatchMode ? '退出批量管理' : '批量管理'"
              :aria-label="state.boardBatchMode ? '退出批量管理' : '批量管理'"
              @click="toggleBoardBatch"
            >
              <Icon name="check-square" :size="15" />
            </button>
          </template>
          <template v-if="state.boardBatchMode">
            <span class="board-batch-count">已选 {{ state.selectedCardIds.length }} 张卡片</span>
            <span class="board-batch-actions">
              <button
                class="icon-btn danger"
                title="移除选中卡片"
                aria-label="移除选中卡片"
                :disabled="!state.selectedCardIds.length"
                @click="batchRemoveCards"
              >
                <Icon name="trash" :size="15" />
              </button>
              <button
                class="icon-btn"
                title="退出批量管理"
                aria-label="退出批量管理"
                @click="exitBoardBatch"
              >
                <Icon name="x" :size="15" />
              </button>
            </span>
          </template>
        </div>

        <NoteEditor v-if="state.mode === 'notes' && state.note" />
        <div v-else-if="state.mode === 'notes'" class="empty">
          <div class="empty-icon"><Icon name="note" :size="26" /></div>
          <p>选择左侧的笔记，或新建一篇开始写。</p>
          <button class="primary" @click="newNote(null)">
            <Icon name="plus" :size="15" /> 新建笔记
          </button>
        </div>
        <BoardView
          v-if="state.mode === 'boards'"
          @column-context="(col, e) => openColumnMenu(col, e, 'main')"
        />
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

    <div
      v-if="colMenu"
      class="context-backdrop"
      @click="colMenu = null"
      @contextmenu.prevent="colMenu = null"
    ></div>
    <div
      v-if="colMenu"
      class="context-menu"
      :style="{ left: colMenu.x + 'px', top: colMenu.y + 'px' }"
    >
      <button @click="renameColumnFromMenu">重命名列</button>
      <button class="danger" @click="deleteColumnFromMenu">删除列</button>
    </div>

    <SettingsModal v-if="settingsOpen" @close="settingsOpen = false" />
    <AppDialog />
  </div>
</template>
