import { reactive, watch } from 'vue'
import * as api from './lib/api'
import { flushPending, hasPendingChanges, discardPending } from './lib/saveBridge'
import { topLevelIds } from './lib/selection'
import { alertDialog, confirmDialog, saveChoiceDialog } from './dialog'

export const state = reactive({
  flat: [],
  tree: [],
  expanded: {},
  currentId: null,
  note: null,
  backlinks: [],
  mode: 'notes', // notes | boards | trash
  view: 'notes', // notes | search | boards | trash（活动栏）
  openTabs: [],
  saveState: '已保存',
  batchMode: false,
  selectedIds: [],
  renamingId: null,
  renameDraft: '',
  renamingColumnId: null,
  renamingColumnSurface: '',
  renameColumnDraft: '',
  boards: [],
  boardId: null,
  boardData: null,
  boardDetails: {},
  boardNoteIds: [],
  expandedBoards: {},
  expandedBoardColumns: {},
  boardBatchMode: false,
  selectedCardIds: [],
  sidebarBoardBatchMode: false,
  selectedSidebarBoardIds: [],
  selectedSidebarColumnIds: [],
  selectedSidebarCardIds: [],
  trash: [],
  aiConfig: { base_url: '', model: '', has_key: false }
})

let openSeq = 0

function buildTree(flat) {
  const map = new Map()
  for (const n of flat) {
    if (!n.board_only) map.set(n.id, { ...n, children: [] })
  }
  const roots = []
  for (const n of map.values()) {
    const p = n.parent_id != null ? map.get(n.parent_id) : null
    if (p) p.children.push(n)
    else roots.push(n)
  }
  const sortRec = (arr) => {
    arr.sort((a, b) => (a.title || '').localeCompare(b.title || '', 'zh-Hans-CN'))
    arr.forEach((x) => sortRec(x.children))
  }
  sortRec(roots)
  return roots
}

function rebuildBoardNoteIds() {
  const ids = new Set()
  for (const data of Object.values(state.boardDetails)) {
    for (const card of data.cards) ids.add(card.note_id)
  }
  state.boardNoteIds = [...ids]
}

function syncCardTitle(id, title) {
  for (const data of Object.values(state.boardDetails)) {
    for (const card of data.cards) {
      if (card.note_id === id) card.title = title
    }
  }
}

export async function refreshTree() {
  state.flat = await api.listTree()
  state.tree = buildTree(state.flat)
  state.trash = await api.listTrash()
  state.openTabs = state.openTabs.filter((id) => state.flat.some((n) => n.id === id))
  state.selectedIds = state.selectedIds.filter((id) => state.flat.some((n) => n.id === id))
  if (state.currentId && !state.flat.some((n) => n.id === state.currentId)) {
    openSeq++
    state.note = null
    state.currentId = null
  }
}

export async function refreshBoards() {
  state.boards = await api.listBoards()
  if (state.boardId && !state.boards.some((b) => b.id === state.boardId)) {
    state.boardId = null
  }
  if (!state.boardId && state.boards.length) state.boardId = state.boards[0].id
  if (!state.boards.length) state.boardData = null
  const details = await Promise.allSettled(
    state.boards.map(async (b) => [b.id, await api.boardData(b.id)])
  )
  state.boardDetails = Object.fromEntries(
    details.filter((d) => d.status === 'fulfilled').map((d) => d.value)
  )
  const boardIds = new Set(state.boards.map((b) => b.id))
  const columnIds = new Set(
    Object.values(state.boardDetails).flatMap((d) => d.columns.map((c) => c.id))
  )
  const cardIds = new Set(
    Object.values(state.boardDetails).flatMap((d) => d.cards.map((c) => c.id))
  )
  state.selectedSidebarBoardIds = state.selectedSidebarBoardIds.filter((id) => boardIds.has(id))
  state.selectedSidebarColumnIds = state.selectedSidebarColumnIds.filter((id) =>
    columnIds.has(id)
  )
  state.selectedSidebarCardIds = state.selectedSidebarCardIds.filter((id) => cardIds.has(id))
  rebuildBoardNoteIds()
}

let boardSeq = 0

export async function loadBoard(id) {
  if (state.boardId !== id) setBoardBatchMode(false)
  const seq = ++boardSeq
  state.boardId = id
  const data = await api.boardData(id)
  if (seq !== boardSeq) return
  state.boardData = data
  state.boardDetails[id] = data
  state.selectedCardIds = state.selectedCardIds.filter((cardId) =>
    data.cards.some((c) => c.id === cardId)
  )
  rebuildBoardNoteIds()
}

export async function openNote(id, keepView = false) {
  if (state.currentId === id && state.note) {
    openSeq++
    state.mode = 'notes'
    if (!keepView) state.view = 'notes'
    return
  }
  // 先保存当前笔记，再替换 state.note；失败就不切，避免 pending 被下一次输入覆盖。
  if (!(await flushPending())) return
  const seq = ++openSeq
  const note = await api.getNote(id)
  if (seq !== openSeq) return
  if (!note) {
    if (state.currentId === id) {
      state.note = null
      state.currentId = null
    }
    return
  }
  state.note = note
  state.currentId = id
  state.mode = 'notes'
  if (!keepView) state.view = 'notes'
  if (!state.openTabs.includes(id)) state.openTabs.push(id)
  // 展开所有祖先，保证侧栏能看到当前笔记
  let p = note.parent_id
  while (p != null) {
    state.expanded[p] = true
    const meta = state.flat.find((n) => n.id === p)
    p = meta ? meta.parent_id : null
  }
  const backlinks = await api.backlinks(id)
  if (seq === openSeq) state.backlinks = backlinks
}

export async function closeTab(id) {
  const idx = state.openTabs.indexOf(id)
  if (idx < 0) return
  if (state.currentId === id && hasPendingChanges()) {
    const choice = await saveChoiceDialog()
    if (!choice || choice === 'cancel') return
    if (choice === 'save' && !(await flushPending())) return
    if (choice === 'discard') discardPending()
  }
  state.openTabs.splice(idx, 1)
  if (state.currentId !== id) return
  const next = state.openTabs[idx] ?? state.openTabs[idx - 1]
  if (next != null) {
    await openNote(next, true)
  } else {
    openSeq++
    state.note = null
    state.currentId = null
    if (state.view === 'boards') state.mode = 'boards'
  }
}

export async function newNote(parentId = null) {
  const id = await api.createNote(parentId, '未命名笔记', '')
  if (parentId != null) state.expanded[parentId] = true
  await refreshTree()
  await openNote(id)
  return id
}

export async function persistNote(p) {
  const content = p.content && !p.content.endsWith('\n') ? `${p.content}\n` : p.content
  await api.updateNote(p.id, p.title, content)
  const meta = state.flat.find((x) => x.id === p.id)
  if (meta && meta.title !== p.title) {
    meta.title = p.title
    state.tree = buildTree(state.flat)
  }
  syncCardTitle(p.id, p.title)
  return content
}

export async function renameNote(id, title) {
  await api.renameNote(id, title)
  const meta = state.flat.find((n) => n.id === id)
  if (meta) meta.title = title
  if (state.note?.id === id) state.note.title = title
  syncCardTitle(id, title)
  state.tree = buildTree(state.flat)
}

export async function removeNote(id) {
  // 删当前笔记前先落盘，保证回收站里是最新内容；失败则不删。
  if (state.currentId === id && !(await flushPending())) return
  await api.deleteNote(id)
  if (state.currentId === id) {
    openSeq++
    state.note = null
    state.currentId = null
  }
  await refreshTree()
  if (state.currentId && !state.flat.some((n) => n.id === state.currentId)) {
    state.note = null
    state.currentId = null
  }
}

export async function removeNotes(ids) {
  if (!ids.length) return false
  // 当前笔记可能在被删的子树里；先落盘，失败就整批不动。
  if (!(await flushPending())) return false
  const roots = topLevelIds(state.flat, ids)
  try {
    for (const id of roots) await api.deleteNote(id)
  } catch (e) {
    await alertDialog({ title: '批量删除失败', message: String(e) })
    await refreshTree()
    return false
  }
  await refreshTree()
  return true
}

async function deleteNotesOfCards(cards) {
  const ids = [...new Set(cards.map((c) => c.note_id))]
  if (!ids.length) return true
  if (!(await flushPending())) return false
  for (const noteId of topLevelIds(state.flat, ids)) {
    await api.deleteNote(noteId)
  }
  return true
}

export async function createBoardNote(columnId) {
  const id = await api.createBoardNote(columnId)
  await refreshBoards()
  if (state.boardId) await loadBoard(state.boardId)
  await refreshTree()
  await openNote(id, true)
  return id
}

export async function removeBoardColumn(id) {
  const ok = await confirmDialog({
    title: '删除列',
    message: '列里的卡片和笔记会一起移入回收站。',
    confirmText: '删除',
    danger: true
  })
  if (!ok) return
  let cards = []
  for (const data of Object.values(state.boardDetails)) {
    if (data.columns.some((c) => c.id === id)) {
      cards = data.cards.filter((c) => c.column_id === id)
      break
    }
  }
  try {
    if (!(await deleteNotesOfCards(cards))) return
    await api.deleteColumn(id)
  } catch (e) {
    await alertDialog({ title: '删除列失败', message: String(e) })
    await refreshTree()
    return
  }
  await refreshBoards()
  if (state.boardId) await loadBoard(state.boardId)
  await refreshTree()
}

export async function saveColumnName(col, name) {
  const trimmed = name.trim()
  if (!trimmed || trimmed === col.name) return
  await api.renameColumn(col.id, trimmed)
  await refreshBoards()
  if (state.boardId) await loadBoard(state.boardId)
}

export function startColumnRename(col, surface) {
  state.renamingColumnId = col.id
  state.renamingColumnSurface = surface
  state.renameColumnDraft = col.name
}

export function cancelColumnRename() {
  state.renamingColumnId = null
  state.renamingColumnSurface = ''
}

export async function commitColumnRename(col) {
  if (state.renamingColumnId !== col.id) return
  const name = state.renameColumnDraft
  state.renamingColumnId = null
  state.renamingColumnSurface = ''
  await saveColumnName(col, name)
}

export async function deleteBoardContents(boardId) {
  const cards = state.boardDetails[boardId]?.cards || []
  try {
    if (!(await deleteNotesOfCards(cards))) return false
    await api.deleteBoard(boardId)
    return true
  } catch (e) {
    await alertDialog({ title: '删除看板失败', message: String(e) })
    await refreshTree()
    return false
  }
}

export function setBatchMode(on) {
  state.batchMode = on
  if (!on) state.selectedIds = []
}

export function toggleSelected(id) {
  const idx = state.selectedIds.indexOf(id)
  if (idx >= 0) state.selectedIds.splice(idx, 1)
  else state.selectedIds.push(id)
}

function clearSidebarBoardSelection() {
  state.selectedSidebarBoardIds = []
  state.selectedSidebarColumnIds = []
  state.selectedSidebarCardIds = []
}

export function setBoardBatchMode(on) {
  state.boardBatchMode = on
  if (!on) state.selectedCardIds = []
  if (on) {
    state.sidebarBoardBatchMode = false
    clearSidebarBoardSelection()
  }
}

export function toggleCardSelected(id) {
  const idx = state.selectedCardIds.indexOf(id)
  if (idx >= 0) state.selectedCardIds.splice(idx, 1)
  else state.selectedCardIds.push(id)
}

export function setSidebarBoardBatchMode(on) {
  state.sidebarBoardBatchMode = on
  if (!on) clearSidebarBoardSelection()
  if (on) {
    state.boardBatchMode = false
    state.selectedCardIds = []
  }
}

export function toggleSidebarSelected(kind, id) {
  const key =
    kind === 'board'
      ? 'selectedSidebarBoardIds'
      : kind === 'column'
        ? 'selectedSidebarColumnIds'
        : 'selectedSidebarCardIds'
  const list = state[key]
  const idx = list.indexOf(id)
  if (idx >= 0) list.splice(idx, 1)
  else list.push(id)
}

export async function removeBoardSelection(boardIds, columnIds, cardIds) {
  const boardSet = new Set(boardIds)
  const columnSet = new Set(columnIds)
  const columnBoard = new Map()
  const cardColumn = new Map()
  for (const data of Object.values(state.boardDetails)) {
    for (const col of data.columns) columnBoard.set(col.id, col.board_id)
    for (const card of data.cards) cardColumn.set(card.id, card.column_id)
  }
  const notesCards = []
  for (const id of boardIds) {
    const data = state.boardDetails[id]
    if (data) notesCards.push(...data.cards)
  }
  const topColumns = []
  for (const id of columnIds) {
    const boardId = columnBoard.get(id)
    if (boardSet.has(boardId)) continue
    topColumns.push(id)
    const data = state.boardDetails[boardId]
    if (data) notesCards.push(...data.cards.filter((c) => c.column_id === id))
  }
  const topCards = []
  for (const id of cardIds) {
    const columnId = cardColumn.get(id)
    if (columnSet.has(columnId) || boardSet.has(columnBoard.get(columnId))) continue
    topCards.push(id)
  }
  try {
    if (!(await deleteNotesOfCards(notesCards))) return false
    for (const id of topCards) await api.deleteCard(id)
    for (const id of topColumns) await api.deleteColumn(id)
    for (const id of boardIds) await api.deleteBoard(id)
  } catch (e) {
    await alertDialog({ title: '移除失败', message: String(e) })
    await refreshTree()
    return false
  }
  await refreshBoards()
  await refreshTree()
  if (state.boardId) await loadBoard(state.boardId)
  return true
}

export async function moveNote(id, parentId) {
  try {
    await api.moveNote(id, parentId)
    if (parentId != null) state.expanded[parentId] = true
    await refreshTree()
  } catch (e) {
    await alertDialog({ title: '无法移动', message: String(e) })
  }
}

export async function restoreTrash(id) {
  await api.restoreNote(id)
  await refreshTree()
}

export async function deleteForever(id) {
  await api.deleteForever(id)
  await refreshTree()
}

export async function emptyTrash() {
  await api.emptyTrash()
  await refreshTree()
}

export async function init() {
  await refreshTree()
  await refreshBoards()
  let saved = null
  try {
    saved = JSON.parse(localStorage.getItem('notable.session') || 'null')
  } catch {}
  if (saved) {
    const tabs = (saved.tabs || []).filter((id) => state.flat.some((n) => n.id === id))
    state.openTabs = tabs
    const target =
      saved.currentId && tabs.includes(saved.currentId)
        ? saved.currentId
        : tabs[tabs.length - 1]
    if (target != null) {
      await openNote(target)
      return
    }
    // 之前有标签但都被删了，退回最近一篇；之前就是零标签则保持空会话。
    if (saved.tabs?.length && state.flat.length) await openNote(state.flat[0].id)
    return
  }
  if (state.flat.length) await openNote(state.flat[0].id)
}

watch(
  () => state.openTabs.join(',') + '|' + state.currentId,
  () => {
    try {
      localStorage.setItem(
        'notable.session',
        JSON.stringify({ tabs: state.openTabs, currentId: state.currentId })
      )
    } catch {}
  }
)
