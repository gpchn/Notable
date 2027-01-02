<script setup>
import {
  computed,
  defineAsyncComponent,
  nextTick,
  onBeforeUnmount,
  onMounted,
  reactive,
  ref,
  watch
} from 'vue'
import { availableMonitors, getCurrentWindow } from '@tauri-apps/api/window'
import { listen } from '@tauri-apps/api/event'
import { PhysicalPosition, PhysicalSize } from '@tauri-apps/api/dpi'
import {
  state,
  init,
  initCloudSync,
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
  deleteForever,
  refreshChatSessions,
  selectChatSession,
  newChatSession,
  renameChatSession,
  deleteChatSession,
  refreshStudySessions,
  selectStudySession,
  renameStudySession,
  deleteStudySession,
  refreshGraph,
  handleMcpWriteRequest,
  cancelMcpWriteRequest,
  openExternalFile,
  cancelPendingNoteOpen,
  isChatSessionBusy,
  isStudySessionBusy
} from './store.js'
import * as api from './lib/api.js'
import { computeGraphView } from './lib/graph.js'
import Icon from './components/Icon.vue'
import TreeItem from './components/TreeItem.vue'
import NoteEditor from './components/NoteEditor.vue'
import AppDialog from './components/AppDialog.vue'
import PendingWritesPanel from './components/PendingWritesPanel.vue'
import { confirmDialog, promptDialog, alertDialog, saveChoiceDialog } from './dialog.js'
import {
  flushPending,
  hasPendingChanges,
  discardPending,
  waitForSaving
} from './lib/saveBridge.js'

const BoardView = defineAsyncComponent(() => import('./components/BoardView.vue'))
const AiPanel = defineAsyncComponent(() => import('./components/AiPanel.vue'))
const StudyView = defineAsyncComponent(() => import('./components/StudyView.vue'))
const GraphView = defineAsyncComponent(() => import('./components/GraphView.vue'))
const NewStudyModal = defineAsyncComponent(() => import('./components/NewStudyModal.vue'))
const OnboardingGuide = defineAsyncComponent(() => import('./components/OnboardingGuide.vue'))
const SettingsView = defineAsyncComponent(() => import('./components/SettingsView.vue'))

const appWindow = getCurrentWindow()
const isMaximized = ref(false)
const studyModalOpen = ref(false)
const guideOpen = ref(false)
const sidebarOpen = ref(true)
const savedWidth = Number(localStorage.getItem('notable.sidebarWidth'))
const sidebarWidth = ref(Number.isFinite(savedWidth) && savedWidth >= 200 ? savedWidth : 300)
const menu = ref(null)
const colMenu = ref(null)
const tabsEl = ref(null)
const draggingTabId = ref(null)
const tabDropTarget = ref('')
const searchQ = ref('')
const hits = ref([])
const searchError = ref('')
const searching = ref(false)
const trashQuery = ref('')
const navItems = [
  ['notes', 'note', '笔记'],
  ['boards', 'board', '看板'],
  ['graph', 'graph', '知识图谱'],
  ['search', 'search', '搜索'],
  ['trash', 'trash', '回收站'],
  ['ai', 'sparkles', 'AI 助手'],
  ['study', 'study', 'AI 导学']
]

let unlistenClose = null
let unlistenResize = null
let unlistenMove = null
let unlistenMcp = null
let unlistenMcpCancel = null
let unlistenExternalFile = null
let geometryTimer = null
let closeConfirmed = false
let closeDiscard = false
let resizeStartX = 0
let resizeStartWidth = 0
let searchTimer = null
let searchSeq = 0
let viewSeq = 0
let settingsReturn = null

const confirmDanger = (title, message, confirmText) =>
  confirmDialog({ title, message, confirmText, danger: true })

function ancestorsOf(id) {
  const out = []
  const seen = new Set([id])
  let cur = state.flat.find((n) => n.id === id)
  cur = cur?.parent_id != null ? state.flat.find((n) => n.id === cur.parent_id) : null
  while (cur) {
    if (seen.has(cur.id)) break
    seen.add(cur.id)
    out.push(cur.title || '未命名笔记')
    cur = cur.parent_id != null ? state.flat.find((n) => n.id === cur.parent_id) : null
  }
  return out // 最近的父级在前
}
const tabs = computed(() => {
  const list = state.openTabs.map((id) => {
    const meta = state.flat.find((n) => n.id === id)
    return { id, title: state.note?.id === id ? state.note.title : (meta?.title ?? ''), dir: [] }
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
const graphViewData = computed(() =>
  computeGraphView({
    nodes: state.graphNodes,
    links: state.graphLinks,
    showParents: state.graphShowParents,
    showIsolated: state.graphShowIsolated
  })
)
const graphSelected = computed(
  () => state.graphNodes.find((n) => n.id === state.graphSelectedId) || null
)
const graphNeighbors = computed(() => {
  const id = state.graphSelectedId
  if (id == null) return []
  const ids = new Set()
  for (const link of state.graphLinks) {
    if (link.source === id) ids.add(link.target)
    else if (link.target === id) ids.add(link.source)
  }
  if (state.graphShowParents) {
    if (graphSelected.value?.parent_id != null) ids.add(graphSelected.value.parent_id)
    for (const node of state.graphNodes) {
      if (node.parent_id === id) ids.add(node.id)
    }
  }
  ids.delete(id)
  const visibleIds = new Set(graphViewData.value.nodes.map((n) => n.id))
  return [...ids]
    .filter((nid) => visibleIds.has(nid))
    .map((nid) => state.graphNodes.find((n) => n.id === nid))
    .filter(Boolean)
    .map((n) => ({ id: n.id, title: n.title || '未命名笔记' }))
})
function graphYearOf(node) {
  const ts = node?.created_at ?? node?.updated_at
  if (!ts) return '未知'
  const year = new Date(ts).getFullYear()
  return Number.isFinite(year) && year > 0 ? String(year) : '未知'
}

const graphCollapsedYears = reactive({})
const graphVisibleNotes = computed(() => {
  const query = state.graphSearch.trim().toLowerCase()
  return graphViewData.value.nodes
    .filter((node) => {
      if (!query) return true
      return (node.title || '未命名笔记').toLowerCase().includes(query)
    })
    .sort((a, b) =>
      (a.title || '未命名笔记').localeCompare(b.title || '未命名笔记', 'zh-Hans-CN')
    )
})
const graphYearGroups = computed(() => {
  const groups = new Map()
  for (const note of graphVisibleNotes.value) {
    const year = graphYearOf(note)
    if (!groups.has(year)) groups.set(year, [])
    groups.get(year).push(note)
  }
  return [...groups.entries()]
    .map(([year, notes]) => ({ year, notes }))
    .sort((a, b) => {
      if (a.year === '未知') return 1
      if (b.year === '未知') return -1
      return Number(b.year) - Number(a.year)
    })
})

function toggleGraphYear(year) {
  graphCollapsedYears[year] = !graphCollapsedYears[year]
}

watch(
  () => state.graphSelectedId,
  (id) => {
    if (id == null) return
    const node = state.graphNodes.find((n) => n.id === id)
    if (node) graphCollapsedYears[graphYearOf(node)] = false
  }
)

function onGraphRowClick(note) {
  if (state.graphSelectedId === note.id) openNote(note.id)
  else state.graphSelectedId = note.id
}
const filteredTrash = computed(() => {
  const q = trashQuery.value.trim().toLowerCase()
  return q ? state.trash.filter((t) => (t.title || '').toLowerCase().includes(q)) : state.trash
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
    tabsEl.value
      ?.querySelector('.tab.active')
      ?.scrollIntoView({ block: 'nearest', inline: 'nearest' })
  }
)

function onTabsWheel(e) {
  if (Math.abs(e.deltaY) <= Math.abs(e.deltaX)) return
  e.currentTarget.scrollLeft += e.deltaY
  e.preventDefault()
}

function clearTabDrag() {
  draggingTabId.value = null
  tabDropTarget.value = ''
}

function onTabDragStart(e, id) {
  if (e.target.closest?.('.tab-close')) {
    e.preventDefault()
    return
  }
  draggingTabId.value = id
  tabDropTarget.value = ''
  e.dataTransfer.effectAllowed = 'move'
  e.dataTransfer.setData('text/x-notable-tab', String(id))
}

function onTabDragOver(e, id) {
  if (draggingTabId.value == null || draggingTabId.value === id) return
  e.preventDefault()
  e.dataTransfer.dropEffect = 'move'
  const rect = e.currentTarget.getBoundingClientRect()
  const side = e.clientX > rect.left + rect.width / 2 ? 'after' : 'before'
  tabDropTarget.value = `${id}:${side}`
}

function onTabDrop(e, id) {
  e.preventDefault()
  e.stopPropagation()
  const raw = e.dataTransfer.getData('text/x-notable-tab')
  const sourceId = raw ? Number(raw) : draggingTabId.value
  const list = [...state.openTabs]
  if (
    sourceId == null ||
    sourceId === id ||
    !list.includes(sourceId) ||
    !list.includes(id)
  ) {
    clearTabDrag()
    return
  }
  const rect = e.currentTarget.getBoundingClientRect()
  const after = e.clientX > rect.left + rect.width / 2
  const from = list.indexOf(sourceId)
  list.splice(from, 1)
  let index = list.indexOf(id)
  if (index < 0) index = list.length
  if (after) index += 1
  list.splice(index, 0, sourceId)
  state.openTabs = list
  clearTabDrag()
}
const toggleBoard = (id) => {
  state.expandedBoards[id] = !state.expandedBoards[id]
}
const toggleColumn = (id) => {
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
  if (state.sidebarBoardBatchMode) toggleSidebarSelected('board', id)
  else openBoard(id)
}

function onSidebarColumnClick(boardId, columnId) {
  if (state.sidebarBoardBatchMode) toggleSidebarSelected('column', columnId)
  else focusBoardColumn(boardId, columnId)
}

function onSidebarCardClick(boardId, card) {
  if (state.sidebarBoardBatchMode) toggleSidebarSelected('card', card.id)
  else openBoardNote(boardId, card.note_id)
}

async function dropCardOnColumn(e, boardId, columnId) {
  if (state.sidebarBoardBatchMode) return
  const id = Number(e.dataTransfer.getData('text/x-notable-card'))
  if (!id) return
  const card = Object.values(state.boardDetails)
    .flatMap((d) => d.cards)
    .find((c) => c.id === id)
  if (card?.column_id === columnId) return
  try {
    await api.moveCard(id, columnId, null)
  } catch (e) {
    await alertDialog({ title: '移动卡片失败', message: String(e) })
    return
  }
  await refreshBoards()
  if (state.boardId) await loadBoard(state.boardId)
}

async function openBoardNote(boardId, id) {
  cancelPendingNoteOpen()
  const seq = ++viewSeq
  if (!(await flushPending())) return
  if (seq !== viewSeq) return
  setBoardBatchMode(false)
  if (!(await loadBoard(boardId))) return
  if (seq !== viewSeq) return
  await openNote(id, true)
}

function onSearch() {
  clearTimeout(searchTimer)
  const q = searchQ.value.trim()
  searchError.value = ''
  hits.value = []
  if (!q) {
    searchSeq++
    searching.value = false
    return
  }
  const seq = ++searchSeq
  searching.value = true
  searchTimer = setTimeout(async () => {
    try {
      const res = await api.searchNotes(q)
      if (seq === searchSeq) hits.value = res
    } catch (e) {
      if (seq === searchSeq) {
        hits.value = []
        searchError.value = String(e)
      }
    } finally {
      if (seq === searchSeq) searching.value = false
    }
  }, 200)
}

async function onTreeDrop(e) {
  const id = Number(e.dataTransfer.getData('text/x-notable-note'))
  if (id) await moveNote(id, null)
}

async function remove(id) {
  const ok = await confirmDanger(
    '删除笔记',
    '这篇笔记及其所有子笔记会一起移入回收站。',
    '移入回收站'
  )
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

async function batchRemove() {
  if (!state.selectedIds.length) return
  const ok = await confirmDanger(
    '批量删除',
    `选中的 ${state.selectedIds.length} 项及其所有子笔记会一起移入回收站。`,
    '移入回收站'
  )
  if (ok && (await removeNotes([...state.selectedIds]))) setBatchMode(false)
}

function enterSidebarBoardBatch() {
  menu.value = null
  colMenu.value = null
  state.renamingColumnId = null
  setSidebarBoardBatchMode(true)
}

async function removeCards(cardIds) {
  const ok = await confirmDanger(
    '批量移除卡片',
    `选中的 ${cardIds.length} 张卡片会从看板移除，笔记本身不会删除。`,
    '移除'
  )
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
  if (state.selectedCardIds.length) await removeCards([...state.selectedCardIds])
}

async function batchRemoveSidebarCards() {
  if (!sidebarBoardSelectionCount.value) return
  const boardIds = [...state.selectedSidebarBoardIds]
  const columnIds = [...state.selectedSidebarColumnIds]
  const cardIds = [...state.selectedSidebarCardIds]
  const hasContainer = boardIds.length > 0 || columnIds.length > 0
  const message = hasContainer
    ? `选中的 ${sidebarBoardSelectionCount.value} 项将被移除；看板或列中的笔记会一起移入回收站，单独的卡片只从看板移除。`
    : `选中的 ${cardIds.length} 张卡片会从看板移除，笔记本身不会删除。`
  const ok = await confirmDanger(hasContainer ? '批量移除' : '批量移除卡片', message, '移除')
  if (ok && (await removeBoardSelection(boardIds, columnIds, cardIds)))
    setSidebarBoardBatchMode(false)
}

async function pickChat(id) {
  await selectChatSession(id)
}

async function newChat() {
  await newChatSession()
}

async function renameChat(s) {
  const name = await promptDialog({ title: '重命名对话', value: s.title || '新对话', placeholder: '对话名称' })
  if (!name || name === s.title) return
  await renameChatSession(s.id, name)
}

async function removeChat(s) {
  if (isChatSessionBusy(s.id)) {
    await alertDialog({ title: '无法删除对话', message: '该对话正在生成回复，请等待完成或取消后重试。' })
    return
  }
  const ok = await confirmDanger('删除对话', '这条对话记录将被永久删除。', '删除')
  if (ok) await deleteChatSession(s.id)
}

async function pickStudy(id) {
  await selectStudySession(id)
}

async function renameStudy(s) {
  const name = await promptDialog({ title: '重命名学习', value: s.title || '', placeholder: '学习主题' })
  if (!name || name === s.title) return
  await renameStudySession(s.id, name)
}

async function removeStudy(s) {
  if (isStudySessionBusy(s.id)) {
    await alertDialog({ title: '无法删除学习记录', message: '该学习记录正在生成回复，请等待完成或取消后重试。' })
    return
  }
  const ok = await confirmDanger(
    '删除学习记录',
    '学习记录和对话会被删除，关联的笔记不会被删除。',
    '删除'
  )
  if (ok) await deleteStudySession(s.id)
}

async function clearTrash() {
  if (await confirmDanger('清空回收站', '回收站里的所有笔记将被永久删除，无法恢复。', '清空'))
    await emptyTrash()
}

async function deleteTrashItem(id) {
  if (await confirmDanger('永久删除', '这棵笔记树将被永久删除，无法恢复。', '永久删除'))
    await deleteForever(id)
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
  if (!saved || typeof saved !== 'object' || Array.isArray(saved)) return
  try {
    const num = (v) => (typeof v === 'number' && Number.isFinite(v) && v > 0 ? v : null)
    const pos = (v) => (typeof v === 'number' && Number.isFinite(v) ? v : null)
    let w = num(saved.w)
    let h = num(saved.h)
    let x = pos(saved.x)
    let y = pos(saved.y)
    if (!w || !h || w < 480 || h < 320) {
      try {
        localStorage.removeItem('notable.window')
      } catch {}
      return
    }
    const monitors = await availableMonitors().catch(() => [])
    if (w && h && monitors.length) {
      const hit =
        x != null && y != null
          ? monitors.find((m) => {
              const a = m.workArea || m
              return (
                x + w > a.position.x &&
                x < a.position.x + a.size.width &&
                y + h > a.position.y &&
                y < a.position.y + a.size.height
              )
            })
          : null
      const target = hit || monitors[0]
      const a = target.workArea || target
      w = Math.min(w, a.size.width)
      h = Math.min(h, a.size.height)
      if (hit) {
        x = Math.max(a.position.x, Math.min(x, a.position.x + a.size.width - w))
        y = Math.max(a.position.y, Math.min(y, a.position.y + a.size.height - h))
      } else {
        x = a.position.x + Math.floor((a.size.width - w) / 2)
        y = a.position.y + Math.floor((a.size.height - h) / 2)
      }
    }
    if (w && h) await appWindow.setSize(new PhysicalSize(w, h))
    if (x != null && y != null) await appWindow.setPosition(new PhysicalPosition(x, y))
  } catch {}
}

function scheduleGeometrySave() {
  clearTimeout(geometryTimer)
  geometryTimer = setTimeout(async () => {
    try {
      if (
        (await appWindow.isMaximized()) ||
        (await appWindow.isMinimized()) ||
        (await appWindow.isFullscreen())
      )
        return
      const size = await appWindow.innerSize()
      const pos = await appWindow.outerPosition()
      if (size.width < 480 || size.height < 320) return
      if (
        typeof size.width !== 'number' ||
        typeof size.height !== 'number' ||
        typeof pos.x !== 'number' ||
        typeof pos.y !== 'number'
      )
        return
      localStorage.setItem(
        'notable.window',
        JSON.stringify({ w: size.width, h: size.height, x: pos.x, y: pos.y })
      )
    } catch {}
  }, 300)
}
const minimizeWindow = () => appWindow.minimize().catch(() => {})
const toggleMaximize = () => appWindow.toggleMaximize().catch(() => {})

async function closeWindow() {
  try {
    const waiting = waitForSaving()
    if (waiting) await waiting
    if (hasPendingChanges()) {
      const choice = await saveChoiceDialog()
      if (!choice || choice === 'cancel') return
      if (choice === 'save' && !(await flushPending())) return
      if (choice === 'discard') {
        discardPending()
        closeDiscard = true
      }
    } else if (!(await flushPending())) return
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
  for (const [type, fn] of [
    ['pointermove', onResize],
    ['pointerup', stopResize],
    ['pointercancel', stopResize],
    ['blur', stopResize]
  ])
    window.addEventListener(type, fn)
  document.body.style.cursor = 'col-resize'
  document.body.style.userSelect = 'none'
}

function onResize(e) {
  sidebarWidth.value = clampSidebarWidth(resizeStartWidth + (e.clientX - resizeStartX))
}

function stopResize() {
  for (const [type, fn] of [
    ['pointermove', onResize],
    ['pointerup', stopResize],
    ['pointercancel', stopResize],
    ['blur', stopResize]
  ])
    window.removeEventListener(type, fn)
  document.body.style.cursor = ''
  document.body.style.userSelect = ''
  try {
    localStorage.setItem('notable.sidebarWidth', String(sidebarWidth.value))
  } catch {}
}

function nudge(step) {
  sidebarWidth.value = clampSidebarWidth(sidebarWidth.value + step)
  try {
    localStorage.setItem('notable.sidebarWidth', String(sidebarWidth.value))
  } catch {}
}

async function setView(v) {
  cancelPendingNoteOpen()
  const seq = ++viewSeq
  const leavesStudy = state.mode === 'study' && v !== 'study'
  const unmountsEditor =
    state.mode === 'notes' &&
    (v === 'boards' || v === 'ai' || v === 'study' || v === 'graph' || v === 'settings')
  // 切换会导致编辑器卸载/替换时先落盘；失败就留在原处。
  if ((leavesStudy || unmountsEditor) && !(await flushPending())) return
  if (seq !== viewSeq) return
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
    if (v === 'study' && state.mode !== 'study') {
      state.mode = 'study'
      return
    }
    if (v === 'ai' && state.mode !== 'ai') {
      state.mode = 'ai'
      return
    }
    if (v === 'graph' && state.mode !== 'graph') {
      state.mode = 'graph'
      await refreshGraph()
      return
    }
    if (v === 'settings') {
      const prev = settingsReturn || { view: 'notes', mode: 'notes' }
      settingsReturn = null
      state.view = prev.view
      state.mode = prev.mode
      sidebarOpen.value = true
      if (prev.mode === 'notes' && !state.note && state.openTabs.length) {
        await openNote(state.openTabs[state.openTabs.length - 1], true)
      }
      return
    }
    sidebarOpen.value = !sidebarOpen.value
    return
  }
  if (state.batchMode) setBatchMode(false)
  if (state.boardBatchMode) setBoardBatchMode(false)
  if (state.sidebarBoardBatchMode) setSidebarBoardBatchMode(false)
  if (v === 'settings') {
    settingsReturn = { view: state.view, mode: state.mode }
    state.view = 'settings'
    state.mode = 'settings'
    sidebarOpen.value = true
    return
  }
  settingsReturn = null
  state.view = v
  sidebarOpen.value = true
  if (v === 'search') {
    state.mode = 'notes'
    return
  }
  if (v === 'trash') {
    state.mode = 'notes'
    await refreshTree()
    return
  }
  if (v === 'ai') {
    state.mode = 'ai'
    const ok = await refreshChatSessions()
    if (seq !== viewSeq) return
    if (ok && state.chatCurrentId == null && state.chatSessions.length) {
      await selectChatSession(state.chatSessions[0].id)
    }
    return
  }
  if (v === 'graph') {
    state.mode = 'graph'
    await refreshGraph()
    return
  }
  if (v === 'study') {
    state.mode = 'study'
    const ok = await refreshStudySessions()
    if (seq !== viewSeq) return
    const sid =
      ok && state.studyCurrentId != null && state.studySessions.some((s) => s.id === state.studyCurrentId)
        ? state.studyCurrentId
        : ok
          ? state.studySessions[0]?.id
          : null
    if (sid != null) await selectStudySession(sid)
    else {
      state.studyCurrentId = null
      state.studySession = null
      state.studyMessages = []
    }
    return
  }
  if (v === 'boards') {
    await refreshBoards()
    if (seq !== viewSeq) return
    if (!state.boardId && state.boards.length) state.boardId = state.boards[0].id
    if (state.boardId) {
      state.expandedBoards[state.boardId] = true
      await loadBoard(state.boardId)
      if (seq !== viewSeq) return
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
  cancelPendingNoteOpen()
  const seq = ++viewSeq
  // 从“看板里的笔记”切回看板会卸载编辑器，先落盘。
  if (state.mode !== 'boards' && !(await flushPending())) return
  if (seq !== viewSeq) return
  if (!(await loadBoard(id))) return
  if (seq !== viewSeq) return
  state.expandedBoards[id] = true
  state.view = 'boards'
  state.mode = 'boards'
}

async function addBoard() {
  const name = await promptDialog({ title: '新建看板', value: '新看板', placeholder: '看板名称' })
  if (!name) return
  let id
  try {
    id = await api.createBoard(name)
  } catch (e) {
    await alertDialog({ title: '新建看板失败', message: String(e) })
    return
  }
  await refreshBoards()
  await openBoard(id)
}

async function addColumn() {
  if (!state.boardId) return
  const name = await promptDialog({ title: '新建列', value: '新列', placeholder: '列名称' })
  if (!name) return
  try {
    await api.createColumn(state.boardId, name)
  } catch (e) {
    await alertDialog({ title: '新建列失败', message: String(e) })
    return
  }
  await loadBoard(state.boardId)
}

async function renameBoard(b) {
  const name = await promptDialog({ title: '重命名看板', value: b.name, placeholder: '看板名称' })
  if (!name || name === b.name) return
  try {
    await api.renameBoard(b.id, name)
  } catch (e) {
    await alertDialog({ title: '重命名看板失败', message: String(e) })
    return
  }
  await refreshBoards()
}

async function removeBoard(b) {
  if (!(await confirmDanger('删除看板', '看板里的列、卡片和笔记会一起移入回收站。', '删除'))) return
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
  menu.value = {
    id,
    x: Math.max(0, Math.min(e.clientX, window.innerWidth - 160)),
    y: Math.max(0, Math.min(e.clientY, window.innerHeight - 104))
  }
}

function openColumnMenu(col, e, surface = 'sidebar') {
  if (state.sidebarBoardBatchMode || state.boardBatchMode) return
  menu.value = null
  colMenu.value = {
    col,
    surface,
    x: Math.max(0, Math.min(e.clientX, window.innerWidth - 160)),
    y: Math.max(0, Math.min(e.clientY, window.innerHeight - 80))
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
  if (e.key !== 'F2' || state.sidebarBoardBatchMode || state.boardBatchMode) return
  e.preventDefault()
  startColumnRename(col, 'sidebar')
}

function onColumnRenameEnter(e, col) {
  if (e.isComposing || e.keyCode === 229) return
  e.preventDefault()
  commitColumnRename(col)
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
  cancelPendingNoteOpen()
  const seq = ++viewSeq
  if (!(await flushPending())) return
  if (seq !== viewSeq) return
  if (state.boardId !== boardId) {
    await openBoard(boardId)
    if (state.boardId !== boardId) return
  } else {
    if (seq !== viewSeq) return
    state.view = 'boards'
    if (state.mode !== 'boards') state.mode = 'boards'
  }
  await nextTick()
  document
    .querySelector(`.column[data-column-id="${columnId}"]`)
    ?.scrollIntoView({ behavior: 'smooth', block: 'nearest', inline: 'center' })
}

function startRename(id) {
  state.renameDraft = state.flat.find((n) => n.id === id)?.title || ''
  state.renamingId = id
  menu.value = null
}

function menuAction(fn) {
  const id = menu.value?.id
  menu.value = null
  if (id != null) fn(id)
}

function onKeydown(e) {
  if (e.defaultPrevented) return
  if (e.key === 'F11') {
    e.preventDefault()
    toggleFullscreen()
    return
  }
  if (e.key === 'Escape' && (menu.value || colMenu.value)) {
    e.preventDefault()
    menu.value = null
    colMenu.value = null
    return
  }
  const mod = e.ctrlKey && !e.shiftKey && !e.altKey && !e.isComposing
  const key = (e.key || '').toLowerCase()
  if (mod && (key === 'w' || key === 't')) {
    e.preventDefault()
    menu.value = null
    if (document.querySelector('.modal-mask')) return
    if (key === 'w') {
      if (state.mode === 'notes' && state.currentId != null) closeTab(state.currentId)
    } else if (state.mode === 'boards') addBoard()
    else if (state.mode === 'ai') newChat()
    else if (state.mode === 'study') studyModalOpen.value = true
    else if (state.mode === 'settings') return
    else newNote(null)
    return
  }
  if (e.ctrlKey && !e.shiftKey && !e.altKey && key === 'b') {
    e.preventDefault()
    if (document.querySelector('.modal-mask')) return
    sidebarOpen.value = !sidebarOpen.value
  }
}

async function toggleFullscreen() {
  try {
    await appWindow.setFullscreen(!(await appWindow.isFullscreen()))
  } catch {}
}

async function onCloseRequested(event) {
  try {
    const discard = closeDiscard
    closeDiscard = false
    if (discard) {
      closeConfirmed = false
      return
    }
    const confirmed = closeConfirmed
    closeConfirmed = false
    if (!confirmed) {
      const waiting = waitForSaving()
      if (waiting) await waiting
    }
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
      if (choice === 'save' && !(await flushPending())) event.preventDefault()
      return
    }
    if (!(await flushPending())) event.preventDefault()
  } catch {
    event.preventDefault()
  }
}

async function initWithRecovery() {
  for (;;) {
    try {
      await init()
      return true
    } catch (e) {
      const message = String(e)
      if (!message.includes('数据库已锁定')) {
        await alertDialog({ title: '启动失败', message })
        return false
      }
      const key = await promptDialog({
        title: '解锁数据库',
        message,
        placeholder: '输入恢复密钥',
        confirmText: '解锁'
      })
      if (!key) {
        await alertDialog({ title: '数据库未解锁', message: '未输入恢复密钥，无法打开数据库。' })
        return false
      }
      try {
        await api.unlockDatabase(key)
      } catch (err) {
        await alertDialog({ title: '解锁失败', message: String(err) })
      }
    }
  }
}

function guideSeen() {
  try {
    return localStorage.getItem('notable.guideSeen') === '1'
  } catch {
    return false
  }
}

function closeGuide() {
  guideOpen.value = false
  try {
    localStorage.setItem('notable.guideSeen', '1')
  } catch {}
}

async function startGuide() {
  if (state.view === 'settings') await setView('settings')
  if (state.view !== 'notes') await setView('notes')
  if (state.view === 'notes') sidebarOpen.value = true
  guideOpen.value = true
}

onMounted(async () => {
  window.addEventListener('resize', refreshMaximized)
  window.addEventListener('keydown', onKeydown)
  const initPromise = initWithRecovery()
  const run = (fn) => Promise.resolve().then(fn)
  await Promise.allSettled([
    run(() => appWindow.onCloseRequested(onCloseRequested)).then((fn) => {
      unlistenClose = fn
    }),
    run(() => appWindow.onResized(scheduleGeometrySave)).then((fn) => {
      unlistenResize = fn
    }),
    run(() => appWindow.onMoved(scheduleGeometrySave)).then((fn) => {
      unlistenMove = fn
    }),
    run(() =>
      listen('mcp-write-request', (event) => {
        handleMcpWriteRequest(event?.payload).catch(() => {})
      })
    ).then((fn) => {
      unlistenMcp = fn
    }),
    run(() =>
      listen('mcp-write-cancel', (event) => {
        cancelMcpWriteRequest(event?.payload?.request_id)
      })
    ).then((fn) => {
      unlistenMcpCancel = fn
    }),
    run(() =>
      listen('open-external-file', async () => {
        try {
          const path = await api.takeCliOpenFile()
          if (path) await openExternalFile(path)
        } catch {}
      })
    ).then((fn) => {
      unlistenExternalFile = fn
    }),
    run(restoreWindow)
  ])
  refreshMaximized()
  const ready = await initPromise
  initCloudSync().catch(() => {})
  requestAnimationFrame(() => {
    refreshBoards().catch(() => {})
  })
  try {
    const cliPath = await api.takeCliOpenFile()
    if (cliPath) await openExternalFile(cliPath)
  } catch {}
  if (ready && !guideSeen()) await startGuide()
})

onBeforeUnmount(() => {
  unlistenClose?.()
  unlistenResize?.()
  unlistenMove?.()
  unlistenMcp?.()
  unlistenMcpCancel?.()
  unlistenExternalFile?.()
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
          v-for="[v, icon, label] in navItems"
          :key="v"
          class="activity-btn"
          :class="{ active: state.view === v }"
          :aria-pressed="state.view === v"
          :title="label"
          :aria-label="label"
          :data-guide="'nav-' + v"
          @click="setView(v)"
        >
          <Icon :name="icon" :size="19" />
        </button>
        <div class="activity-spacer"></div>
        <button
          class="activity-btn"
          :class="{ active: state.view === 'settings' }"
          :aria-pressed="state.view === 'settings'"
          title="设置"
          aria-label="设置"
          data-guide="nav-settings"
          @click="setView('settings')"
        >
          <Icon name="settings" :size="19" />
        </button>
      </nav>
      <aside
        v-if="state.view !== 'settings'"
        class="sidebar"
        :data-guide="'sidebar-' + state.view"
        :class="{ collapsed: !sidebarOpen }"
        :inert="!sidebarOpen"
        :style="sidebarOpen ? { width: sidebarWidth + 'px', flexBasis: sidebarWidth + 'px' } : null"
      >
        <template v-if="state.view === 'notes'">
          <div class="side-head notes-head" data-tauri-drag-region>
            <span>{{
              state.batchMode ? '已选 ' + state.selectedIds.length + ' 项' : '笔记树'
            }}</span>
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
                  @click="setBatchMode(false)"
                >
                  <Icon name="x" :size="14" />
                </button>
              </template>
              <template v-else>
                <button class="icon-btn" title="批量管理" aria-label="批量管理" @click="enterBatch">
                  <Icon name="check-square" :size="14" />
                </button>
                <button
                  class="icon-btn"
                  title="新建笔记"
                  aria-label="新建笔记"
                  data-guide="new-note"
                  @click="newNote(null)"
                >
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
              @add-child="newNote"
              @remove="remove"
              @move="moveNote"
              @context="openMenu"
              @rename="startRename"
            />
          </div>
        </template>
        <template v-else-if="state.view === 'search'">
          <div class="side-head" data-tauri-drag-region><span>搜索</span></div>
          <div class="search-wrap">
            <div class="input-icon">
              <Icon name="search" :size="15" class="icon" />
              <input
                v-model="searchQ"
                autocomplete="off"
                @input="onSearch"
                placeholder="搜索笔记…"
                aria-label="搜索笔记"
              />
            </div>
          </div>
          <div class="search-results">
            <div v-if="searchError" class="search-empty" :title="searchError">
              <Icon name="search" :size="22" />
              <span>搜索失败</span>
            </div>
            <div v-else-if="searching" class="search-empty">
              <Icon name="search" :size="22" />
              <span>搜索中…</span>
            </div>
            <div v-else-if="searchQ.trim() && !hits.length" class="search-empty">
              <Icon name="search" :size="22" /><span>没有匹配的笔记</span>
            </div>
            <button v-for="h in hits" :key="h.id" class="search-hit" @click="openNote(h.id, true)">
              <span class="hit-main"
                ><span class="hit-title">{{ h.title || '未命名笔记' }}</span
                ><span class="hit-snippet">{{ h.snippet }}</span></span
              >
            </button>
          </div>
        </template>
        <template v-else-if="state.view === 'boards'">
          <div class="side-head" data-tauri-drag-region>
            <span>{{
              state.sidebarBoardBatchMode ? '已选 ' + sidebarBoardSelectionCount + ' 项' : '看板'
            }}</span>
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
                  @click="setSidebarBoardBatchMode(false)"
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
                    state.sidebarBoardBatchMode && state.selectedSidebarBoardIds.includes(b.id)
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
                  <button title="重命名看板" aria-label="重命名看板" @click.stop="renameBoard(b)">
                    <Icon name="edit" :size="13" />
                  </button>
                  <button title="删除看板" aria-label="删除看板" @click.stop="removeBoard(b)">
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
                <template v-for="col in state.boardDetails[b.id]?.columns || []" :key="col.id">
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
                      autocomplete="off"
                      :value="state.renameColumnDraft"
                      @input="state.renameColumnDraft = $event.target.value"
                      @keydown.stop
                      @keydown.enter="onColumnRenameEnter($event, col)"
                      @keydown.esc.prevent="cancelColumnRename"
                      @blur="commitColumnRename(col)"
                      @click.stop
                    />
                    <span v-else class="board-col-name">{{ col.name }}</span>
                    <span class="board-col-tail">
                      <span
                        v-if="!state.sidebarBoardBatchMode && !state.boardBatchMode"
                        class="row-actions"
                      >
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
                    <div class="board-cards">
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
              <input v-model="trashQuery" autocomplete="off" placeholder="搜索回收站…" aria-label="搜索回收站" />
            </div>
          </div>
          <div v-if="state.trash.length" class="trash-side-list">
            <div v-if="!filteredTrash.length" class="side-muted">没有匹配</div>
            <div v-for="t in filteredTrash" :key="t.id" class="trash-side-row">
              <span>{{ t.title || '未命名笔记' }}</span>
              <button class="icon-btn" title="还原" aria-label="还原" @click="restoreTrash(t.id)">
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
          </div>
        </template>
        <template v-else-if="state.view === 'graph'">
          <div class="side-head" data-tauri-drag-region>
            <span>知识图谱</span>
            <span class="side-head-actions">
              <button
                class="icon-btn"
                :class="{ on: state.graphSettingsOpen }"
                title="图谱设置"
                aria-label="图谱设置"
                @click="state.graphSettingsOpen = !state.graphSettingsOpen"
              >
                <Icon name="settings" :size="14" />
              </button>
              <button
                class="icon-btn"
                title="刷新图谱"
                aria-label="刷新图谱"
                :disabled="state.graphLoading"
                @click="refreshGraph"
              >
                <Icon name="restore" :size="14" />
              </button>
            </span>
          </div>
          <div class="search-wrap">
            <div class="input-icon">
              <Icon name="search" :size="15" class="icon" />
              <input
                v-model="state.graphSearch"
                autocomplete="off"
                placeholder="筛选笔记标题…"
                aria-label="筛选图谱节点"
              />
            </div>
          </div>
          <div v-if="state.graphSettingsOpen" class="graph-settings">
            <label class="graph-option">
              <input v-model="state.graphShowParents" type="checkbox" />
              <span>显示父子层级</span>
            </label>
            <label class="graph-option">
              <input v-model="state.graphShowIsolated" type="checkbox" />
              <span>显示孤立笔记</span>
            </label>
            <label class="graph-option">
              <input v-model="state.graphAnimate" type="checkbox" />
              <span>动画</span>
            </label>
          </div>
          <div v-else class="board-list graph-list">
            <div
              v-if="!graphVisibleNotes.length"
              class="side-muted graph-empty-list"
            >
              {{ state.graphNodes.length ? '没有匹配的笔记' : '还没有笔记' }}
            </div>
            <div v-for="group in graphYearGroups" :key="group.year" class="graph-year-group">
              <div class="board-row graph-year-row" @click="toggleGraphYear(group.year)">
                <button
                  class="board-twisty"
                  :aria-label="graphCollapsedYears[group.year] ? '展开年份' : '收起年份'"
                  @click.stop="toggleGraphYear(group.year)"
                >
                  <Icon
                    :name="graphCollapsedYears[group.year] ? 'chevron-right' : 'chevron-down'"
                    :size="13"
                  />
                </button>
                <span class="graph-year-label">{{ group.year }}</span>
                <span class="graph-year-count">{{ group.notes.length }}</span>
              </div>
              <template v-if="!graphCollapsedYears[group.year]">
                <template v-for="note in group.notes" :key="note.id">
                  <div
                    class="board-row graph-note-row"
                    :class="{ active: note.id === state.graphSelectedId }"
                    @click="onGraphRowClick(note)"
                  >
                    <Icon name="note" :size="13" class="session-icon" />
                    <span class="session-title">{{ note.title || '未命名笔记' }}</span>
                  </div>
                  <template v-if="note.id === state.graphSelectedId">
                    <button
                      v-for="nb in graphNeighbors"
                      :key="nb.id"
                      class="board-row graph-neighbor-row"
                      @click.stop="state.graphSelectedId = nb.id"
                    >
                      <Icon name="note" :size="12" class="session-icon" />
                      <span class="session-title">{{ nb.title }}</span>
                    </button>
                  </template>
                </template>
              </template>
            </div>
          </div>
        </template>
        <template v-else-if="state.view === 'ai'">
          <div class="side-head" data-tauri-drag-region>
            <span>AI 助手</span>
            <span class="side-head-actions">
              <button
                class="icon-btn"
                title="新建对话"
                aria-label="新建对话"
                @click="newChat"
              >
                <Icon name="plus" :size="14" />
              </button>
            </span>
          </div>
          <div class="board-list session-list">
            <div v-if="!state.chatSessions.length" class="side-muted">还没有对话</div>
            <div
              v-for="s in state.chatSessions"
              :key="s.id"
              class="board-row session-row"
              :class="{ active: s.id === state.chatCurrentId }"
              @click="pickChat(s.id)"
            >
              <button class="board-item" type="button">{{ s.title || '新对话' }}</button>
              <span class="row-actions">
                <button title="重命名" aria-label="重命名" @click.stop="renameChat(s)">
                  <Icon name="edit" :size="13" />
                </button>
                <button title="删除" aria-label="删除" @click.stop="removeChat(s)">
                  <Icon name="trash" :size="13" />
                </button>
              </span>
            </div>
          </div>
        </template>
        <template v-else-if="state.view === 'study'">
          <div class="side-head" data-tauri-drag-region>
            <span>AI 导学</span>
            <span class="side-head-actions">
              <button
                class="icon-btn"
                title="新建学习"
                aria-label="新建学习"
                @click="studyModalOpen = true"
              >
                <Icon name="plus" :size="14" />
              </button>
            </span>
          </div>
          <div class="board-list session-list">
            <div v-if="!state.studySessions.length" class="side-muted">还没有学习记录</div>
            <div
              v-for="s in state.studySessions"
              :key="s.id"
              class="board-row session-row"
              :class="{ active: s.id === state.studyCurrentId }"
              @click="pickStudy(s.id)"
            >
              <button class="board-item" type="button">
                <Icon name="book-open" :size="13" class="session-icon" />
                <span class="session-title">{{ s.title || '未命名学习' }}</span>
              </button>
              <span class="row-actions">
                <button title="重命名" aria-label="重命名" @click.stop="renameStudy(s)">
                  <Icon name="edit" :size="13" />
                </button>
                <button title="删除" aria-label="删除" @click.stop="removeStudy(s)">
                  <Icon name="trash" :size="13" />
                </button>
              </span>
            </div>
          </div>
        </template>
      </aside>
      <div
        v-if="sidebarOpen && state.view !== 'settings'"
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
      <main class="main" :class="{ 'with-resizer': sidebarOpen && state.view !== 'settings' }">
        <div v-if="state.mode === 'notes'" class="editor-bar" data-guide="editor-bar">
          <div ref="tabsEl" class="tabs" @wheel="onTabsWheel">
            <div
              v-for="t in tabs"
              :key="t.id"
              class="tab"
              :class="{
                active: t.id === state.currentId,
                dragging: draggingTabId === t.id,
                'drop-before': tabDropTarget === `${t.id}:before`,
                'drop-after': tabDropTarget === `${t.id}:after`
              }"
              draggable="true"
              @dragstart="onTabDragStart($event, t.id)"
              @dragover="onTabDragOver($event, t.id)"
              @drop="onTabDrop($event, t.id)"
              @dragend="clearTabDrag"
              @click="openNote(t.id, true)"
            >
              <span v-if="t.dir.length" class="tab-dir" :title="t.dir.join(' / ')"
                >{{ t.dir.join(' / ') }} /</span
              >
              <span class="tab-title">{{ t.title || '未命名笔记' }}</span>
              <span
                v-if="t.id === state.currentId && state.saveState !== '已保存'"
                class="tab-dot"
              ></span>
              <button
                class="tab-close"
                title="关闭标签页 (Ctrl+W)"
                aria-label="关闭标签页"
                draggable="false"
                @dragstart.stop.prevent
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
        <div v-else-if="state.mode === 'boards'" class="editor-bar board-toolbar" data-tauri-drag-region>
          <template v-if="state.boardId">
            <button class="board-add-column" title="新建列" @click="addColumn">
              <Icon name="plus" :size="14" /> 新列
            </button>
            <button
              class="icon-btn board-batch-toggle"
              :class="{ on: state.boardBatchMode }"
              :title="state.boardBatchMode ? '退出批量管理' : '批量管理'"
              :aria-label="state.boardBatchMode ? '退出批量管理' : '批量管理'"
              @click="setBoardBatchMode(!state.boardBatchMode)"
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
                @click="setBoardBatchMode(false)"
              >
                <Icon name="x" :size="15" />
              </button>
            </span>
          </template>
        </div>
        <NoteEditor v-if="state.mode === 'notes' && state.note" />
        <div v-else-if="state.mode === 'notes'" class="empty">
          <div class="empty-icon"><Icon name="note" :size="26" /></div>
          <p data-guide-avoid>选择左侧的笔记，或新建一篇开始写。</p>
          <button class="primary" data-guide-avoid @click="newNote(null)">
            <Icon name="plus" :size="15" /> 新建笔记
          </button>
        </div>
        <BoardView
          v-else-if="state.mode === 'boards'"
          @column-context="(col, e) => openColumnMenu(col, e, 'main')"
        />
        <AiPanel v-else-if="state.mode === 'ai'" />
        <StudyView v-else-if="state.mode === 'study'" @new-study="studyModalOpen = true" />
        <GraphView v-else-if="state.mode === 'graph'" />
        <SettingsView v-else-if="state.mode === 'settings'" @open-guide="startGuide" />
      </main>
    </div>
    <div
      v-if="menu"
      class="context-backdrop"
      @click="menu = null"
      @contextmenu.prevent="menu = null"
    ></div>
    <div v-if="menu" class="context-menu" :style="{ left: menu.x + 'px', top: menu.y + 'px' }">
      <button @click="startRename(menu.id)">重命名</button>
      <button @click="menuAction(newNote)">新建子笔记</button>
      <button class="danger" @click="menuAction(remove)">删除</button>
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
    <NewStudyModal v-if="studyModalOpen" @close="studyModalOpen = false" />
    <OnboardingGuide v-if="guideOpen" @close="closeGuide" />
    <PendingWritesPanel />
    <AppDialog />
  </div>
</template>
