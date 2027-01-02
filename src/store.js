import { reactive, watch } from 'vue'
import * as api from './lib/api.js'
import {
  flushPending,
  hasPendingChanges,
  discardPending,
  waitForSaving
} from './lib/saveBridge.js'
import { topLevelIds } from './lib/selection.js'
import {
  retrieve,
  isFollowUpQuery,
  SYSTEM_PROMPT,
  STUDY_SYSTEM_PROMPT,
  cleanNoteTitle
} from './lib/ai.js'
import {
  ASSISTANT_TOOLS,
  MUTATING_TOOLS,
  parseToolArgs,
  previewText,
  isWritingRequest,
  isImageRequest,
  hasInvalidImageMarkdown
} from './lib/aiTools.js'
import { alertDialog, confirmDialog, saveChoiceDialog } from './dialog.js'
import {
  clampStudyProgress,
  extractStudyProgress,
  findStudyProgress
} from './lib/studyProgress.js'

function loadGraphPrefs() {
  try {
    const raw = JSON.parse(localStorage.getItem('notable.graphSettings') || 'null')
    return raw && typeof raw === 'object' ? raw : {}
  } catch {
    return {}
  }
}

function loadAutoSavePref() {
  try {
    return localStorage.getItem('notable.autoSave') === '1'
  } catch {
    return false
  }
}

const AUTOSAVE_DELAY_OPTIONS = [1000, 2000, 3000, 5000, 10000]

function loadAutoSaveDelayPref() {
  try {
    const raw = Number(localStorage.getItem('notable.autoSaveDelay'))
    return AUTOSAVE_DELAY_OPTIONS.includes(raw) ? raw : 1000
  } catch {
    return 1000
  }
}

const savedGraphPrefs = loadGraphPrefs()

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
  autoSave: loadAutoSavePref(),
  autoSaveDelay: loadAutoSaveDelayPref(),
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
  aiConfig: { provider: 'notable', base_url: '', model: '', has_key: false, key_required: true },
  cloudSync: {
    logged_in: false,
    server_url: '',
    email: '',
    last_backup_at: 0,
    status: 'idle',
    error: '',
    dirty: false,
    conflicts: 0
  },
  chatSessions: [],
  chatCurrentId: null,
  chatMessages: [],
  chatLoading: false,
  studySessions: [],
  studyCurrentId: null,
  studySession: null,
  studyMessages: [],
  studyLoading: false,
  studyHiddenNotice: '',
  graphNodes: [],
  graphLinks: [],
  graphSelectedId: null,
  graphSearch: '',
  graphShowParents: savedGraphPrefs.showParents !== false,
  graphShowIsolated: savedGraphPrefs.showIsolated !== false,
  graphAnimate: savedGraphPrefs.animate !== false,
  graphSettingsOpen: false,
  graphLoading: false,
  graphLoaded: false,
  pendingWrites: []
})
let openSeq = 0
let boardSeq = 0

export function cancelPendingNoteOpen() {
  openSeq++
}
let chatSeq = 0
let studySeq = 0
let graphSeq = 0
let creatingChatSession = false
const activeChatSessions = new Set()
const chatLiveMessages = new Map()
const activeStudySessions = new Set()
const studyLiveMessages = new Map()

function syncChatLoading() {
  state.chatLoading =
    state.chatCurrentId != null && activeChatSessions.has(state.chatCurrentId)
}

function syncStudyLoading() {
  state.studyLoading =
    state.studyCurrentId != null && activeStudySessions.has(state.studyCurrentId)
}

function endChatSession(sid) {
  if (sid != null) {
    activeChatSessions.delete(sid)
    chatLiveMessages.delete(sid)
  }
  syncChatLoading()
}

function endStudySession(sid) {
  if (sid != null) {
    activeStudySessions.delete(sid)
    studyLiveMessages.delete(sid)
  }
  syncStudyLoading()
}

function removeMessagesWhere(target, predicate) {
  for (let i = target.length - 1; i >= 0; i--) {
    if (predicate(target[i])) target.splice(i, 1)
  }
}

const findNote = (id) => state.flat.find((n) => n.id === id)
const noteExists = (id) => state.flat.some((n) => n.id === id)
const setTree = () => {
  state.tree = buildTree(state.flat)
}
const toggleIn = (list, id) => {
  const i = list.indexOf(id)
  if (i >= 0) list.splice(i, 1)
  else list.push(id)
}
const clearSidebarBoardSelection = () =>
  Object.assign(state, {
    selectedSidebarBoardIds: [],
    selectedSidebarColumnIds: [],
    selectedSidebarCardIds: []
  })

function buildTree(flat) {
  const map = new Map()
  for (const n of flat) if (!n.board_only && !n.external_path) map.set(n.id, { ...n, children: [] })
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
  state.boardNoteIds = [
    ...new Set(Object.values(state.boardDetails).flatMap((d) => d.cards.map((c) => c.note_id)))
  ]
}

function syncCardTitle(id, title) {
  for (const data of Object.values(state.boardDetails))
    for (const card of data.cards) if (card.note_id === id) card.title = title
}

export async function refreshTree() {
  let flat, trash
  try {
    ;[flat, trash] = await Promise.all([api.listTree(), api.listTrash()])
  } catch (e) {
    const message = String(e)
    if (message.includes('数据库已锁定')) throw e
    await alertDialog({ title: '加载笔记失败', message })
    return false
  }
  state.flat = flat
  state.trash = trash
  setTree()
  if (state.note && state.note.id === state.currentId) {
    const meta = findNote(state.note.id)
    if (meta) {
      state.note.parent_id = meta.parent_id
      state.note.ai_visibility = meta.ai_visibility
      state.note.ai_visible = meta.ai_visible
    }
  }
  state.openTabs = state.openTabs.filter(noteExists)
  state.selectedIds = state.selectedIds.filter(noteExists)
  if (state.currentId && !noteExists(state.currentId)) {
    openSeq++
    state.note = null
    state.currentId = null
    if (state.view === 'boards') state.mode = 'boards'
  }
  if (state.currentId) {
    const id = state.currentId
    try {
      const backlinks = await api.backlinks(id)
      if (state.currentId === id) state.backlinks = backlinks
    } catch {
      if (state.currentId === id) state.backlinks = []
    }
  } else {
    state.backlinks = []
  }
  return true
}

export async function refreshBoards() {
  try {
    const boards = await api.listBoards()
    const details = await Promise.all(boards.map(async (b) => [b.id, await api.boardData(b.id)]))
    state.boards = boards
    state.boardDetails = Object.fromEntries(details)
  } catch (e) {
    await alertDialog({ title: '加载看板失败', message: String(e) })
    return false
  }
  if (state.boardId && !state.boards.some((b) => b.id === state.boardId)) state.boardId = null
  if (!state.boardId && state.boards.length) state.boardId = state.boards[0].id
  state.boardData = state.boardId ? state.boardDetails[state.boardId] || null : null
  const currentCardIds = new Set((state.boardData?.cards || []).map((c) => c.id))
  state.selectedCardIds = state.selectedCardIds.filter((id) => currentCardIds.has(id))
  const vals = Object.values(state.boardDetails)
  const boardIds = new Set(state.boards.map((b) => b.id))
  const columnIds = new Set(vals.flatMap((d) => d.columns.map((c) => c.id)))
  const cardIds = new Set(vals.flatMap((d) => d.cards.map((c) => c.id)))
  state.selectedSidebarBoardIds = state.selectedSidebarBoardIds.filter((id) => boardIds.has(id))
  state.selectedSidebarColumnIds = state.selectedSidebarColumnIds.filter((id) => columnIds.has(id))
  state.selectedSidebarCardIds = state.selectedSidebarCardIds.filter((id) => cardIds.has(id))
  rebuildBoardNoteIds()
  return true
}

export async function loadBoard(id) {
  const seq = ++boardSeq
  let data
  try {
    data = await api.boardData(id)
  } catch (e) {
    if (seq === boardSeq) await alertDialog({ title: '加载看板失败', message: String(e) })
    return false
  }
  if (seq !== boardSeq) return false
  if (state.boardId !== id) setBoardBatchMode(false)
  state.boardId = id
  state.boardData = data
  state.boardDetails[id] = data
  state.selectedCardIds = state.selectedCardIds.filter((cardId) =>
    data.cards.some((c) => c.id === cardId)
  )
  rebuildBoardNoteIds()
  return true
}

export async function openExternalFile(path) {
  const target = String(path || '').trim()
  if (!target) return false
  if (!(await flushPending())) return false
  let note
  try {
    note = await api.openExternalMd(target)
  } catch (e) {
    await alertDialog({ title: '打开外部文件失败', message: String(e) })
    return false
  }
  if (!note) return false
  await refreshTree()
  if (!findNote(note.id)) await refreshTree()
  if (state.currentId === note.id) await reloadCurrentNote()
  else await openNote(note.id)
  return true
}

export async function openNote(id, keepView = false) {
  if (state.currentId === id && state.note) {
    if (state.mode !== 'notes' && !(await flushPending())) return
    openSeq++
    state.mode = 'notes'
    if (!keepView) state.view = 'notes'
    return
  }
  // 先保存当前笔记，再替换 state.note；失败就不切，避免 pending 被下一次输入覆盖。
  if (!(await flushPending())) return
  const seq = ++openSeq
  const backlinksPromise = api.backlinks(id).catch(() => [])
  let note
  try {
    note = await api.getNote(id)
  } catch (e) {
    if (seq === openSeq) await alertDialog({ title: '打开笔记失败', message: String(e) })
    return
  }
  if (seq !== openSeq) return
  if (!note) {
    if (state.currentId === id) {
      state.note = null
      state.currentId = null
      state.backlinks = []
    }
    return
  }
  state.note = note
  state.currentId = id
  state.backlinks = []
  state.mode = 'notes'
  if (!keepView) state.view = 'notes'
  if (!state.openTabs.includes(id)) state.openTabs.push(id)
  // 展开所有祖先，保证侧栏能看到当前笔记
  let p = note.parent_id
  const seen = new Set([id])
  while (p != null && !seen.has(p)) {
    seen.add(p)
    state.expanded[p] = true
    p = findNote(p)?.parent_id ?? null
  }
  try {
    const backlinks = await backlinksPromise
    if (seq === openSeq) state.backlinks = backlinks
  } catch {
    if (seq === openSeq) state.backlinks = []
  }
}

export async function closeTab(id) {
  const idx = state.openTabs.indexOf(id)
  if (idx < 0) return
  if (state.currentId === id) {
    const waiting = waitForSaving()
    if (waiting) await waiting
  }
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
    if (state.currentId === id) {
      openSeq++
      state.note = null
      state.currentId = null
      state.backlinks = []
      if (state.view === 'boards') state.mode = 'boards'
    }
  } else {
    openSeq++
    state.note = null
    state.currentId = null
    state.backlinks = []
    if (state.view === 'boards') state.mode = 'boards'
  }
}

export async function reloadCurrentNote() {
  const id = state.currentId
  if (id == null) return null
  if (hasPendingChanges()) return state.note
  const backlinksPromise = api.backlinks(id).catch(() => [])
  let note
  try {
    note = await api.getNote(id)
  } catch {
    return null
  }
  if (state.currentId !== id) return null
  if (hasPendingChanges()) return state.note
  if (!note) {
    state.note = null
    state.currentId = null
    state.backlinks = []
    return null
  }
  state.note = note
  try {
    const backlinks = await backlinksPromise
    if (state.currentId === id) state.backlinks = backlinks
  } catch {
    if (state.currentId === id) state.backlinks = []
  }
  return note
}

function hasHiddenChatSources() {
  const hiddenIds = new Set(state.flat.filter((n) => !n.ai_visible).map((n) => n.id))
  return state.chatMessages.some(
    (m) =>
      Array.isArray(m.sources) &&
      m.sources.some((src) => src && src.id != null && hiddenIds.has(Number(src.id)))
  )
}

async function blockHiddenChatSources() {
  if (!hasHiddenChatSources()) return false
  await alertDialog({
    title: '此对话包含已隐藏笔记',
    message: '旧对话引用了已对 AI 隐藏的笔记，历史不会再发送给模型。请新建对话继续。'
  })
  return true
}

export async function newNote(parentId = null) {
  if (!(await flushPending())) return null
  let id
  try {
    id = await api.createNote(parentId, '未命名笔记', '')
  } catch (e) {
    await alertDialog({ title: '新建笔记失败', message: String(e) })
    return null
  }
  if (parentId != null) state.expanded[parentId] = true
  await refreshTree()
  await openNote(id)
  return id
}

export async function persistNote(p) {
  const raw = typeof p.content === 'string' ? p.content : ''
  const content = raw && !raw.endsWith('\n') ? `${raw}\n` : raw
  await api.updateNote(p.id, p.title, content)
  const meta = findNote(p.id)
  if (meta && meta.title !== p.title) {
    meta.title = p.title
    setTree()
  }
  syncCardTitle(p.id, p.title)
  return content
}

export async function renameNote(id, title, silent = false) {
  try {
    await api.renameNote(id, title)
  } catch (e) {
    if (!silent) await alertDialog({ title: '重命名失败', message: String(e) })
    return false
  }
  const meta = findNote(id)
  if (meta) meta.title = title
  if (state.note?.id === id) state.note.title = title
  syncCardTitle(id, title)
  setTree()
  return true
}

export async function removeNote(id) {
  // 当前笔记可能是被删笔记的子孙，删除前统一落盘；失败则不删。
  if (!(await flushPending())) return false
  try {
    await api.deleteNote(id)
  } catch (e) {
    await alertDialog({ title: '删除失败', message: String(e) })
    return false
  }
  if (state.currentId === id) {
    openSeq++
    state.note = null
    state.currentId = null
  }
  await refreshTree()
  return true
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
  for (const noteId of topLevelIds(state.flat, ids)) await api.deleteNote(noteId)
  return true
}

export async function createBoardNote(columnId) {
  if (!(await flushPending())) return null
  let id
  try {
    id = await api.createBoardNote(columnId)
  } catch (e) {
    await alertDialog({ title: '新建笔记失败', message: String(e) })
    return null
  }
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
    await refreshBoards()
    await refreshTree()
    return
  }
  await refreshBoards()
  if (state.boardId) await loadBoard(state.boardId)
  await refreshTree()
}

export async function saveColumnName(col, name) {
  const trimmed = name.trim()
  if (!trimmed || trimmed === col.name) return true
  try {
    await api.renameColumn(col.id, trimmed)
  } catch (e) {
    await alertDialog({ title: '重命名列失败', message: String(e) })
    return false
  }
  await refreshBoards()
  if (state.boardId) await loadBoard(state.boardId)
  return true
}

export function startColumnRename(col, surface) {
  Object.assign(state, {
    renamingColumnId: col.id,
    renamingColumnSurface: surface,
    renameColumnDraft: col.name
  })
}

export function cancelColumnRename() {
  Object.assign(state, { renamingColumnId: null, renamingColumnSurface: '' })
}

export async function commitColumnRename(col) {
  if (state.renamingColumnId !== col.id) return
  const name = state.renameColumnDraft
  cancelColumnRename()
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
    await refreshBoards()
    await refreshTree()
    return false
  }
}

export function setBatchMode(on) {
  state.batchMode = on
  if (!on) state.selectedIds = []
}

export function toggleSelected(id) {
  toggleIn(state.selectedIds, id)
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
  toggleIn(state.selectedCardIds, id)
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
  toggleIn(state[key], id)
}

export async function removeBoardSelection(boardIds, columnIds, cardIds) {
  const boardSet = new Set(boardIds.filter((id) => state.boards.some((b) => b.id === id)))
  const columnBoard = new Map()
  const cardColumn = new Map()
  for (const data of Object.values(state.boardDetails)) {
    for (const col of data.columns) columnBoard.set(col.id, col.board_id)
    for (const card of data.cards) cardColumn.set(card.id, card.column_id)
  }
  const columnSet = new Set(columnIds.filter((id) => columnBoard.has(id)))
  const notesCards = []
  for (const id of boardSet) notesCards.push(...(state.boardDetails[id]?.cards || []))
  const topColumns = columnIds.filter(
    (id) => columnSet.has(id) && !boardSet.has(columnBoard.get(id))
  )
  for (const id of topColumns) {
    const boardId = columnBoard.get(id)
    notesCards.push(...(state.boardDetails[boardId]?.cards || []).filter((c) => c.column_id === id))
  }
  const topCards = cardIds.filter((id) => {
    if (!cardColumn.has(id)) return false
    const columnId = cardColumn.get(id)
    return !columnSet.has(columnId) && !boardSet.has(columnBoard.get(columnId))
  })
  try {
    if (!(await deleteNotesOfCards(notesCards))) return false
    for (const id of topCards) await api.deleteCard(id)
    for (const id of topColumns) await api.deleteColumn(id)
    for (const id of boardSet) await api.deleteBoard(id)
  } catch (e) {
    await alertDialog({ title: '移除失败', message: String(e) })
    await refreshBoards()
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
  try {
    await api.restoreNote(id)
  } catch (e) {
    await alertDialog({ title: '还原失败', message: String(e) })
    return false
  }
  await refreshTree()
  return true
}

export async function deleteForever(id) {
  try {
    await api.deleteForever(id)
  } catch (e) {
    await alertDialog({ title: '永久删除失败', message: String(e) })
    return false
  }
  await refreshTree()
  return true
}

export async function emptyTrash() {
  try {
    await api.emptyTrash()
  } catch (e) {
    await alertDialog({ title: '清空回收站失败', message: String(e) })
    return false
  }
  await refreshTree()
  return true
}

export async function refreshGraph() {
  const seq = ++graphSeq
  state.graphLoading = true
  try {
    const data = await api.graphData()
    if (seq !== graphSeq) return false
    state.graphNodes = data?.nodes || []
    state.graphLinks = data?.links || []
    if (
      state.graphSelectedId != null &&
      !state.graphNodes.some((n) => n.id === state.graphSelectedId)
    ) {
      state.graphSelectedId = null
    }
    state.graphLoaded = true
    return true
  } catch (e) {
    if (seq === graphSeq) await alertDialog({ title: '加载关系图谱失败', message: String(e) })
    return false
  } finally {
    if (seq === graphSeq) state.graphLoading = false
  }
}

export function selectGraphNode(id) {
  state.graphSelectedId = id
}

export async function refreshChatSessions(silent = false) {
  try {
    state.chatSessions = await api.listChatSessions()
  } catch (e) {
    if (!silent) await alertDialog({ title: '加载对话历史失败', message: String(e) })
    return false
  }
  if (state.chatCurrentId != null && !state.chatSessions.some((s) => s.id === state.chatCurrentId)) {
    state.chatCurrentId = null
    state.chatMessages = []
    syncChatLoading()
  }
  return true
}

function fallbackChatTitle(question) {
  const cleaned = String(question || '')
    .replace(/\s+/g, ' ')
    .trim()
  return cleaned.slice(0, 24) || '新对话'
}

async function generateChatTitle(question) {
  try {
    const answer = await api.aiChat([
      {
        role: 'system',
        content:
          '你负责给 AI 对话起一个自然、随手的小标题，像用户自己给这段对话标的简短备注。' +
          '优先保留用户原话里最有辨识度的关键词或说法，口语一点、具体一点；' +
          '不要写成“关于……的探讨”“……总结”“……分析”“……研究”之类的正式标题，也不要泛泛的“问题解答”“新对话”。' +
          '只输出标题，不要解释、不要引号、不要编号，通常 4–12 个字，最多 18 个字。'
      },
      {
        role: 'user',
        content: `请为下面这段对话生成一个简短标题：\n${String(question || '').slice(0, 500)}`
      }
    ])
    return cleanNoteTitle(answer, fallbackChatTitle(question)).slice(0, 24)
  } catch {
    return fallbackChatTitle(question)
  }
}

const chatTitleJobs = new Set()

async function nameChatSession(sessionId, seedText, force = false) {
  if (sessionId == null || chatTitleJobs.has(sessionId)) return
  const session = state.chatSessions.find((s) => s.id === sessionId)
  if (!session) return
  const beforeTitle = (session.title || '').trim()
  if (!force && beforeTitle && beforeTitle !== '新对话') return
  const fallback = fallbackChatTitle(seedText)
  if (!beforeTitle || beforeTitle === '新对话') session.title = fallback
  chatTitleJobs.add(sessionId)
  try {
    const title = await generateChatTitle(seedText)
    const current = state.chatSessions.find((s) => s.id === sessionId)
    if (!current) return
    const nowTitle = (current.title || '').trim()
    // 用户已手动改名则不要被后台生成的标题覆盖
    if (nowTitle && nowTitle !== '新对话' && nowTitle !== beforeTitle && nowTitle !== fallback) return
    await api.renameChatSession(sessionId, title)
    await refreshChatSessions(true)
  } catch {
  } finally {
    chatTitleJobs.delete(sessionId)
  }
}

export async function selectChatSession(id) {
  const seq = ++chatSeq
  const prevId = state.chatCurrentId
  const prevMessages = state.chatMessages
  if (prevId != null && activeChatSessions.has(prevId)) {
    chatLiveMessages.set(prevId, prevMessages)
  }
  const cached = chatLiveMessages.get(id)
  state.chatCurrentId = id
  if (cached) {
    state.chatMessages = cached
    syncChatLoading()
    return true
  }
  state.chatMessages = []
  syncChatLoading()
  try {
    const msgs = await api.listChatMessages(id)
    if (seq === chatSeq) {
      const live = chatLiveMessages.get(id)
      state.chatMessages = live || msgs
      const session = state.chatSessions.find((s) => s.id === id)
      const firstUser = (live || msgs).find((m) => m.role === 'user')
      if (
        session &&
        firstUser &&
        (!(session.title || '').trim() || session.title === '新对话')
      ) {
        nameChatSession(id, firstUser.content, true).catch(() => {})
      }
    }
  } catch (e) {
    if (seq === chatSeq) {
      state.chatCurrentId = prevId
      state.chatMessages = prevMessages
      syncChatLoading()
      await alertDialog({ title: '加载对话失败', message: String(e) })
    }
    return false
  }
  syncChatLoading()
  return true
}

export async function newChatSession() {
  if (creatingChatSession) return null
  creatingChatSession = true
  let id
  try {
    id = await api.createChatSession('新对话')
  } catch (e) {
    await alertDialog({ title: '新建对话失败', message: String(e) })
    return null
  } finally {
    creatingChatSession = false
  }
  await refreshChatSessions()
  await selectChatSession(id)
  return id
}

export async function renameChatSession(id, title) {
  const trimmed = (title || '').trim()
  if (!trimmed) return false
  try {
    await api.renameChatSession(id, trimmed)
  } catch (e) {
    await alertDialog({ title: '重命名失败', message: String(e) })
    return false
  }
  await refreshChatSessions()
  return true
}

export function isChatSessionBusy(id) {
  return activeChatSessions.has(id) || (state.chatLoading && state.chatCurrentId === id)
}

export function isStudySessionBusy(id) {
  return activeStudySessions.has(id) || (state.studyLoading && state.studyCurrentId === id)
}

export async function deleteChatSession(id) {
  if (activeChatSessions.has(id)) return false
  try {
    await api.deleteChatSession(id)
  } catch (e) {
    await alertDialog({ title: '删除对话失败', message: String(e) })
    return false
  }
  const wasCurrent = state.chatCurrentId === id
  await refreshChatSessions()
  if (wasCurrent) {
    state.chatCurrentId = null
    state.chatMessages = []
    syncChatLoading()
    const next = state.chatSessions[0]
    if (next) await selectChatSession(next.id)
  }
  return true
}

const toolResult = (value) => JSON.stringify(value)

function trackNoteSource(toolSources, id, title) {
  const numericId = Number(id)
  if (!Number.isInteger(numericId)) return
  const existing = toolSources.find(
    (s) => s && s.id != null && Number(s.id) === numericId
  )
  if (existing) {
    if (!existing.title && title) existing.title = title
    return
  }
  toolSources.push({ id: numericId, title: title || '未命名笔记' })
}

async function runReadTool(name, args, toolSources) {
  switch (name) {
    case 'list_notes': {
      const notes = await api.listTreeForAi()
      return {
        total: notes.length,
        notes: notes.slice(0, 300).map((n) => ({
          id: n.id,
          title: n.title || '未命名笔记',
          parent_id: n.parent_id,
          board_only: n.board_only || undefined
        }))
      }
    }
    case 'search_notes': {
      const query = String(args.query ?? '').trim()
      if (!query) return { error: 'query 不能为空' }
      const hits = await api.searchNotesForAi(query)
      const returned = hits.slice(0, 12)
      for (const h of returned) trackNoteSource(toolSources, h.id, h.title)
      return {
        query,
        total: hits.length,
        hits: returned.map((h) => ({
          id: h.id,
          title: h.title || '未命名笔记',
          snippet: h.snippet
        }))
      }
    }
    case 'read_note': {
      const id = Number(args.note_id)
      if (!Number.isInteger(id)) return { error: 'note_id 必须是整数' }
      const note = await api.getNoteForAi(id)
      if (!note) return { error: '笔记不存在或在回收站中' }
      const flat = await api.listTreeForAi()
      const children = flat
        .filter((n) => n.parent_id === id)
        .map((n) => ({ id: n.id, title: n.title || '未命名笔记' }))
      trackNoteSource(toolSources, note.id, note.title)
      for (const child of children) trackNoteSource(toolSources, child.id, child.title)
      return {
        id: note.id,
        title: note.title,
        parent_id: note.parent_id,
        content: previewText(note.content || '', 12000),
        children
      }
    }
    case 'web_search': {
      const query = String(args.query ?? '').trim()
      if (!query) return { error: 'query 不能为空' }
      const results = await api.webSearch(query)
      const list = []
      for (const r of results.slice(0, 4)) {
        if (!r.url) continue
        let entry = toolSources.find((s) => s.url === r.url)
        if (!entry) {
          entry = { title: r.title || r.url, url: r.url }
          toolSources.push(entry)
        }
        list.push({
          citation: toolSources.indexOf(entry) + 1,
          title: entry.title,
          url: r.url,
          snippet: r.snippet || '',
          content: previewText(r.content || '', 1500)
        })
      }
      return { query, results: list }
    }
    case 'image_search': {
      const query = String(args.query ?? '').trim()
      if (!query) return { error: 'query 不能为空' }
      const results = await api.imageSearch(query)
      return {
        query,
        images: results.slice(0, 8).map((r) => ({
          url: r.url,
          thumbnail: r.thumbnail || '',
          title: r.title || ''
        }))
      }
    }
    case 'list_boards': {
      const boards = await api.listBoards()
      return { boards }
    }
    case 'get_board': {
      const boards = await api.listBoards()
      const targetId = args.board_id != null ? Number(args.board_id) : null
      if (targetId != null && !Number.isInteger(targetId)) return { error: 'board_id 必须是整数' }
      const wanted = targetId != null ? boards.filter((b) => b.id === targetId) : boards
      if (!wanted.length) return { error: '看板不存在' }
      const out = []
      for (const b of wanted) {
        const data = await api.boardDataForAi(b.id)
        for (const c of data.cards) trackNoteSource(toolSources, c.note_id, c.title)
        out.push({
          id: b.id,
          name: b.name,
          columns: data.columns.map((c) => ({ id: c.id, name: c.name })),
          cards: data.cards.map((c) => ({
            id: c.id,
            column_id: c.column_id,
            note_id: c.note_id,
            title: c.title || '未命名笔记'
          }))
        })
      }
      return { boards: out }
    }
    default:
      return null
  }
}

async function loadBoardRecords() {
  const boards = await api.listBoards()
  const map = new Map()
  for (const board of boards) {
    map.set(board.id, await api.boardData(board.id))
  }
  return { boards, map }
}

function findColumnInfo(boards, dataMap, columnId) {
  for (const board of boards) {
    const data = dataMap.get(board.id)
    if (!data) continue
    const column = data.columns.find((c) => c.id === columnId)
    if (column) return { board, data, column }
  }
  return null
}

function findCardInfo(boards, dataMap, cardId) {
  for (const board of boards) {
    const data = dataMap.get(board.id)
    if (!data) continue
    const card = data.cards.find((c) => c.id === cardId)
    if (card) {
      const column = data.columns.find((c) => c.id === card.column_id) || null
      return { board, data, card, column }
    }
  }
  return null
}

function summaryNoteTitles(flat, ids, max = 6) {
  const map = new Map(flat.map((n) => [n.id, n.title || '未命名笔记']))
  const names = ids.map((id) => map.get(id)).filter(Boolean)
  if (!names.length) return ''
  const shown = names.slice(0, max).join('、')
  return names.length > max ? `${shown} 等 ${names.length} 篇` : shown
}

function hiddenEffectiveIds(notes) {
  return new Set((notes || []).filter((n) => !n.ai_visible).map((n) => n.id))
}

async function requireVisibleNote(id, error = '笔记不存在或在回收站中') {
  const note = await api.getNote(id)
  if (!note || !note.ai_visible || note.external_path) return null
  return note
}

async function prepareMutation(name, args) {
  if (name === 'create_board') {
    const boardName = String(args.name ?? '').trim()
    if (!boardName) return { error: '看板名称不能为空' }
    return {
      title: '新建看板',
      confirmText: '新建看板',
      danger: false,
      message: `将新建看板《${boardName}》。`,
      execute: async () => {
        const id = await api.createBoard(boardName)
        await refreshBoards()
        return { ok: true, board_id: id, name: boardName }
      }
    }
  }
  if (name === 'rename_board') {
    const boardId = Number(args.board_id)
    const newName = String(args.name ?? '').trim()
    if (!Number.isInteger(boardId)) return { error: 'board_id 必须是整数' }
    if (!newName) return { error: '看板名称不能为空' }
    const boards = await api.listBoards()
    const board = boards.find((b) => b.id === boardId)
    if (!board) return { error: '看板不存在' }
    if (newName === board.name) return { error: '看板名称未变化' }
    return {
      title: '重命名看板',
      confirmText: '重命名',
      danger: false,
      message: `将看板《${board.name}》改名为《${newName}》。`,
      execute: async () => {
        await api.renameBoard(boardId, newName)
        await refreshBoards()
        return { ok: true, board_id: boardId, name: newName }
      }
    }
  }
  if (name === 'delete_board') {
    const boardId = Number(args.board_id)
    if (!Number.isInteger(boardId)) return { error: 'board_id 必须是整数' }
    const boards = await api.listBoards()
    const board = boards.find((b) => b.id === boardId)
    if (!board) return { error: '看板不存在' }
    const data = await api.boardData(boardId)
    const flat = await api.listTree()
    const hiddenIds = hiddenEffectiveIds(flat)
    if (data.cards.some((c) => hiddenIds.has(c.note_id))) {
      return { error: '看板包含对 AI 隐藏的笔记，无法执行该操作' }
    }
    const noteIds = [...new Set(data.cards.map((c) => c.note_id))]
    const top = topLevelIds(flat, noteIds)
    const titles = summaryNoteTitles(flat, top)
    return {
      title: '删除看板',
      confirmText: '删除看板',
      danger: true,
      message: `将删除看板《${board.name}》及其所有列和卡片。${
        top.length
          ? `\n其中 ${top.length} 篇笔记会一起移入回收站${titles ? `：${titles}` : ''}。`
          : '\n看板中没有卡片笔记。'
      }`,
      execute: async () => {
        if (!(await flushPending())) throw new Error('当前笔记保存失败，操作已取消')
        const freshData = await api.boardData(boardId)
        const freshFlat = await api.listTree()
        const freshHidden = hiddenEffectiveIds(freshFlat)
        if (freshData.cards.some((c) => freshHidden.has(c.note_id))) {
          throw new Error('看板包含对 AI 隐藏的笔记，无法执行该操作')
        }
        const freshTop = topLevelIds(
          freshFlat,
          [...new Set(freshData.cards.map((c) => c.note_id))]
        )
        for (const id of freshTop) await api.deleteNote(id)
        await api.deleteBoard(boardId)
        if (state.boardId === boardId) setBoardBatchMode(false)
        await refreshBoards()
        await refreshTree()
        if (state.boardId) await loadBoard(state.boardId)
        return { ok: true, board_id: boardId, trashed_notes: freshTop.length }
      }
    }
  }
  if (name === 'create_column') {
    const boardId = Number(args.board_id)
    const colName = String(args.name ?? '').trim()
    if (!Number.isInteger(boardId)) return { error: 'board_id 必须是整数' }
    if (!colName) return { error: '列名称不能为空' }
    const boards = await api.listBoards()
    const board = boards.find((b) => b.id === boardId)
    if (!board) return { error: '看板不存在' }
    return {
      title: '新建列',
      confirmText: '新建列',
      danger: false,
      message: `将在看板《${board.name}》中新建列《${colName}》。`,
      execute: async () => {
        const id = await api.createColumn(boardId, colName)
        await refreshBoards()
        if (state.boardId === boardId) await loadBoard(boardId)
        return { ok: true, board_id: boardId, column_id: id, name: colName }
      }
    }
  }
  if (name === 'rename_column') {
    const columnId = Number(args.column_id)
    const newName = String(args.name ?? '').trim()
    if (!Number.isInteger(columnId)) return { error: 'column_id 必须是整数' }
    if (!newName) return { error: '列名称不能为空' }
    const { boards, map } = await loadBoardRecords()
    const info = findColumnInfo(boards, map, columnId)
    if (!info) return { error: '列不存在' }
    if (info.column.name === newName) return { error: '列名称未变化' }
    return {
      title: '重命名列',
      confirmText: '重命名',
      danger: false,
      message: `将看板《${info.board.name}》的列《${info.column.name}》改名为《${newName}》。`,
      execute: async () => {
        await api.renameColumn(columnId, newName)
        await refreshBoards()
        if (state.boardId === info.board.id) await loadBoard(info.board.id)
        return { ok: true, column_id: columnId, name: newName }
      }
    }
  }
  if (name === 'delete_column') {
    const columnId = Number(args.column_id)
    if (!Number.isInteger(columnId)) return { error: 'column_id 必须是整数' }
    const { boards, map } = await loadBoardRecords()
    const info = findColumnInfo(boards, map, columnId)
    if (!info) return { error: '列不存在' }
    const flat = await api.listTree()
    const hiddenIds = hiddenEffectiveIds(flat)
    if (
      info.data.cards.some(
        (c) => c.column_id === columnId && hiddenIds.has(c.note_id)
      )
    ) {
      return { error: '列包含对 AI 隐藏的笔记，无法执行该操作' }
    }
    const noteIds = [...new Set(info.data.cards.filter((c) => c.column_id === columnId).map((c) => c.note_id))]
    const top = topLevelIds(flat, noteIds)
    const titles = summaryNoteTitles(flat, top)
    return {
      title: '删除列',
      confirmText: '删除列',
      danger: true,
      message: `将删除看板《${info.board.name}》的列《${info.column.name}》及其卡片。${
        top.length
          ? `\n其中 ${top.length} 篇笔记会一起移入回收站${titles ? `：${titles}` : ''}。`
          : '\n列中没有卡片笔记。'
      }`,
      execute: async () => {
        if (!(await flushPending())) throw new Error('当前笔记保存失败，操作已取消')
        const freshData = await api.boardData(info.board.id)
        if (!freshData.columns.some((c) => c.id === columnId)) {
          throw new Error('列不存在')
        }
        const freshCards = freshData.cards.filter((c) => c.column_id === columnId)
        const freshFlat = await api.listTree()
        const freshHidden = hiddenEffectiveIds(freshFlat)
        if (freshCards.some((c) => freshHidden.has(c.note_id))) {
          throw new Error('列包含对 AI 隐藏的笔记，无法执行该操作')
        }
        const freshTop = topLevelIds(
          freshFlat,
          [...new Set(freshCards.map((c) => c.note_id))]
        )
        for (const id of freshTop) await api.deleteNote(id)
        await api.deleteColumn(columnId)
        await refreshBoards()
        if (state.boardId) await loadBoard(state.boardId)
        await refreshTree()
        return { ok: true, column_id: columnId, trashed_notes: freshTop.length }
      }
    }
  }
  if (name === 'create_card') {
    const columnId = Number(args.column_id)
    const noteId = Number(args.note_id)
    if (!Number.isInteger(columnId) || !Number.isInteger(noteId)) {
      return { error: 'column_id 和 note_id 必须是整数' }
    }
    const { boards, map } = await loadBoardRecords()
    const info = findColumnInfo(boards, map, columnId)
    if (!info) return { error: '列不存在' }
    const note = await requireVisibleNote(noteId)
    if (!note) return { error: '笔记不存在或在回收站中' }
    const noteTitle = note.title || '未命名笔记'
    return {
      title: '添加卡片',
      confirmText: '添加卡片',
      danger: false,
      message: `将笔记《${noteTitle}》添加到看板《${info.board.name}》的列《${info.column.name}》中。`,
      execute: async () => {
        const id = await api.createCard(columnId, noteId)
        await refreshBoards()
        if (state.boardId === info.board.id) await loadBoard(info.board.id)
        return { ok: true, card_id: id, column_id: columnId, note_id: noteId }
      }
    }
  }
  if (name === 'delete_card') {
    const cardId = Number(args.card_id)
    if (!Number.isInteger(cardId)) return { error: 'card_id 必须是整数' }
    const { boards, map } = await loadBoardRecords()
    const info = findCardInfo(boards, map, cardId)
    if (!info) return { error: '卡片不存在或对应笔记在回收站中' }
    const flat = await api.listTree()
    const noteMeta = flat.find((n) => n.id === info.card.note_id)
    if (noteMeta && !noteMeta.ai_visible) {
      return { error: '卡片不存在或对应笔记对 AI 隐藏' }
    }
    const boardOnly = Boolean(noteMeta?.board_only)
    return {
      title: '移除卡片',
      confirmText: '移除卡片',
      danger: true,
      message: `将从看板《${info.board.name}》的列《${info.column?.name || '未知'}》移除卡片《${info.card.title || '未命名笔记'}》。${
        boardOnly ? '\n该看板专属笔记会回到普通笔记树，不会删除笔记。' : '\n不会删除笔记本身。'
      }`,
      execute: async () => {
        await api.deleteCard(cardId)
        await refreshBoards()
        if (state.boardId) await loadBoard(state.boardId)
        await refreshTree()
        return { ok: true, card_id: cardId, note_id: info.card.note_id }
      }
    }
  }
  if (name === 'create_note') {
    const title = String(args.title ?? '').trim() || '未命名笔记'
    const content = String(args.content ?? '')
    if (hasInvalidImageMarkdown(content)) {
      return {
        error:
          '内容包含空白或占位图片链接；请先调用 image_search 获取真实图片 URL，再用 ![说明](URL) 写入，不能留空占位符。'
      }
    }
    let parentId = null
    let parentTitle = ''
    if (args.parent_id != null) {
      parentId = Number(args.parent_id)
      if (!Number.isInteger(parentId)) return { error: 'parent_id 必须是整数' }
      const parent = await requireVisibleNote(parentId, '父笔记不存在或在回收站中')
      if (!parent) return { error: '父笔记不存在或在回收站中' }
      parentTitle = parent.title || '未命名笔记'
    }
    return {
      title: '新建笔记',
      confirmText: '新建笔记',
      danger: false,
      message: `将新建笔记《${title}》${parentId != null ? `（作为《${parentTitle}》的子笔记）` : '（根级笔记）'}：\n\n${previewText(content) || '（空内容）'}`,
      execute: async () => {
        const id = await api.createNote(parentId, title, content)
        await refreshTree()
        return { ok: true, note_id: id, title, parent_id: parentId }
      }
    }
  }
  if (name === 'append_note') {
    const noteId = Number(args.note_id)
    if (!Number.isInteger(noteId)) return { error: 'note_id 必须是整数' }
    const content = String(args.content ?? '')
    if (!content.trim()) return { error: '追加内容不能为空' }
    if (hasInvalidImageMarkdown(content)) {
      return {
        error:
          '追加内容包含空白或占位图片链接；请先调用 image_search 获取真实图片 URL，再用 ![说明](URL) 写入，不能留空占位符。'
      }
    }
    const note = await requireVisibleNote(noteId)
    if (!note) return { error: '笔记不存在或在回收站中' }
    const noteTitle = note.title || '未命名笔记'
    return {
      title: '追加到笔记',
      confirmText: '追加内容',
      danger: false,
      message: `将向笔记《${noteTitle}》（ID ${noteId}）末尾追加：\n\n${previewText(content)}`,
      execute: async () => {
        if (!(await flushPending())) throw new Error('当前笔记保存失败，操作已取消')
        const fresh = await requireVisibleNote(noteId)
        if (!fresh) throw new Error('笔记不存在或在回收站中')
        const base = (fresh.content || '').replace(/\s+$/, '')
        const next = base ? `${base}\n\n${content}\n` : `${content}\n`
        const saved = await persistNote({ id: noteId, title: fresh.title, content: next })
        if (state.note?.id === noteId) {
          state.note.title = fresh.title
          state.note.content = saved
        }
        await refreshTree()
        return { ok: true, note_id: noteId, title: fresh.title || '未命名笔记' }
      }
    }
  }
  if (name === 'overwrite_note') {
    const noteId = Number(args.note_id)
    if (!Number.isInteger(noteId)) return { error: 'note_id 必须是整数' }
    const hasTitle = args.title != null
    const hasContent = args.content != null
    if (!hasTitle && !hasContent) {
      return { error: 'content 和 title 至少提供一个' }
    }
    const note = await requireVisibleNote(noteId)
    if (!note) return { error: '笔记不存在或在回收站中' }
    const newTitle = hasTitle ? String(args.title).trim() : note.title
    const newContent = hasContent ? String(args.content) : note.content
    if (hasContent && hasInvalidImageMarkdown(newContent)) {
      return {
        error:
          '新内容包含空白或占位图片链接；请先调用 image_search 获取真实图片 URL，再用 ![说明](URL) 写入，不能留空占位符。'
      }
    }
    const noteTitle = note.title || '未命名笔记'
    const titleChanged = newTitle !== note.title
    return {
      title: '覆盖笔记',
      confirmText: '确认覆盖',
      danger: true,
      message: `将覆盖笔记《${noteTitle}》（ID ${noteId}）${titleChanged ? `，并改名为《${newTitle || '未命名笔记'}》` : ''}：\n\n${previewText(newContent) || '（空内容）'}`,
      execute: async () => {
        if (!(await flushPending())) throw new Error('当前笔记保存失败，操作已取消')
        const fresh = await requireVisibleNote(noteId)
        if (!fresh) throw new Error('笔记不存在或在回收站中')
        const finalTitle = hasTitle ? newTitle : fresh.title
        const finalContent = hasContent ? newContent : fresh.content
        const saved = await persistNote({
          id: noteId,
          title: finalTitle,
          content: finalContent
        })
        if (state.note?.id === noteId) {
          state.note.title = finalTitle
          state.note.content = saved
        }
        await refreshTree()
        return { ok: true, note_id: noteId, title: finalTitle || '未命名笔记' }
      }
    }
  }
  if (name === 'move_card') {
    const cardId = Number(args.card_id)
    const columnId = Number(args.column_id)
    const beforeId = args.before_card_id != null ? Number(args.before_card_id) : null
    if (!Number.isInteger(cardId) || !Number.isInteger(columnId)) {
      return { error: 'card_id 和 column_id 必须是整数' }
    }
    if (beforeId != null && !Number.isInteger(beforeId)) {
      return { error: 'before_card_id 必须是整数' }
    }
    const boards = await api.listBoards()
    let card = null
    let fromColumn = null
    let toColumn = null
    let beforeCard = null
    for (const b of boards) {
      const data = await api.boardData(b.id)
      const colMap = new Map(data.columns.map((c) => [c.id, c]))
      const found = data.cards.find((c) => c.id === cardId)
      if (found) {
        card = found
        fromColumn = colMap.get(found.column_id) || null
        toColumn = colMap.get(columnId) || null
        if (beforeId != null && beforeId !== cardId) {
          beforeCard =
            data.cards.find((c) => c.id === beforeId && c.column_id === columnId) || null
        }
        break
      }
    }
    if (!card) return { error: '卡片不存在或对应笔记在回收站中' }
    const cardFlat = await api.listTree()
    const cardMeta = cardFlat.find((n) => n.id === card.note_id)
    if (cardMeta && !cardMeta.ai_visible) {
      return { error: '卡片不存在或对应笔记对 AI 隐藏' }
    }
    if (!toColumn) return { error: '目标列不存在' }
    return {
      title: '移动卡片',
      confirmText: '移动卡片',
      danger: false,
      message: `将卡片《${card.title || '未命名笔记'}》从列《${fromColumn?.name || '未知'}》移动到列《${toColumn.name}》${beforeCard ? `，置于卡片《${beforeCard.title || '未命名笔记'}》之前` : '末尾'}。`,
      execute: async () => {
        await api.moveCard(cardId, columnId, beforeId)
        await refreshBoards()
        if (state.boardId) await loadBoard(state.boardId)
        return { ok: true, card_id: cardId, column_id: columnId }
      }
    }
  }
  return { error: `未知工具：${name}` }
}

const pendingWriteRunners = new Map()
let pendingWriteSeq = 0
let pendingBatchRunning = false

function findPendingWriteItem(id) {
  return state.pendingWrites.find((w) => w.id === id) || null
}

function removePendingWriteItem(id) {
  const index = state.pendingWrites.findIndex((w) => w.id === id)
  if (index >= 0) state.pendingWrites.splice(index, 1)
}

function enqueuePendingWrite({
  id,
  source,
  sessionId = null,
  client = '',
  tool = '',
  title,
  message,
  confirmText,
  danger = false,
  messageRef = null,
  requestId = null,
  timeoutMs = 0,
  timeoutError = '等待确认超时，操作已取消',
  run
}) {
  const itemId = id || `write-${Date.now()}-${++pendingWriteSeq}`
  let resolveSettled
  const settled = new Promise((resolve) => {
    resolveSettled = resolve
  })
  state.pendingWrites.push({
    id: itemId,
    source,
    sessionId,
    client,
    tool,
    title,
    message,
    confirmText,
    danger,
    status: 'pending',
    createdAt: Date.now()
  })
  const runner = {
    run,
    resolve: resolveSettled,
    messageRef,
    requestId,
    timeoutError,
    timer: null,
    running: false
  }
  pendingWriteRunners.set(itemId, runner)
  if (timeoutMs > 0) {
    runner.timer = setTimeout(() => {
      settlePendingWriteRejected(itemId, runner.timeoutError)
    }, timeoutMs)
  }
  return { id: itemId, settled }
}

function clearPendingWriteTimer(runner) {
  if (runner?.timer != null) {
    clearTimeout(runner.timer)
    runner.timer = null
  }
}

function settlePendingWriteRejected(id, error = '用户拒绝执行该操作', { silent = false } = {}) {
  const runner = pendingWriteRunners.get(id)
  if (!runner || runner.running) return
  pendingWriteRunners.delete(id)
  clearPendingWriteTimer(runner)
  removePendingWriteItem(id)
  if (runner.messageRef) {
    runner.messageRef.pending = false
    runner.messageRef.status = 'cancelled'
  }
  runner.resolve(
    silent
      ? { approved: false, cancelled: true, silent: true }
      : { approved: false, cancelled: true, error }
  )
}

async function confirmPendingWrite(id) {
  const runner = pendingWriteRunners.get(id)
  if (!runner || runner.running) return
  runner.running = true
  clearPendingWriteTimer(runner)
  const item = findPendingWriteItem(id)
  if (item) item.status = 'running'
  if (runner.messageRef) runner.messageRef.status = 'running'
  let outcome
  try {
    const result = await runner.run()
    outcome = { approved: true, result }
  } catch (e) {
    outcome = { approved: true, error: String(e) }
  }
  pendingWriteRunners.delete(id)
  removePendingWriteItem(id)
  if (runner.messageRef) runner.messageRef.pending = false
  runner.resolve(outcome)
}

export function resolveToolConfirm(id, approved) {
  if (approved) return confirmPendingWrite(id)
  settlePendingWriteRejected(id)
  return Promise.resolve()
}

export async function resolvePendingWrites(approved) {
  if (pendingBatchRunning) return
  const ids = state.pendingWrites.filter((w) => w.status === 'pending').map((w) => w.id)
  if (!ids.length) return
  if (!approved) {
    for (const id of ids) settlePendingWriteRejected(id)
    return
  }
  pendingBatchRunning = true
  try {
    for (const id of ids) await confirmPendingWrite(id)
  } finally {
    pendingBatchRunning = false
  }
}

function requestToolConfirm(prepared, targetMessages) {
  const id = `confirm-${Date.now()}-${++pendingWriteSeq}`
  targetMessages.push({
    id,
    role: 'confirm',
    pending: true,
    status: 'pending',
    title: prepared.title,
    message: prepared.message,
    confirmText: prepared.confirmText,
    danger: Boolean(prepared.danger)
  })
  const msg = targetMessages[targetMessages.length - 1]
  const { settled } = enqueuePendingWrite({
    id,
    source: 'ai',
    title: prepared.title,
    message: prepared.message,
    confirmText: prepared.confirmText,
    danger: Boolean(prepared.danger),
    messageRef: msg,
    run: () => prepared.execute()
  })
  return settled.then((outcome) => ({ ...outcome, message: msg }))
}

function mutationDoneText(name, result) {
  if (name === 'create_note') return `已新建笔记《${result.title || '未命名笔记'}》`
  if (name === 'append_note' || name === 'overwrite_note') {
    return `已更新笔记《${result.title || '未命名笔记'}》`
  }
  if (name === 'move_card') return '已移动卡片'
  return '已完成'
}

async function queueOrRunToolCall(call, toolSources, toolState, targetMessages) {
  const args = parseToolArgs(call.arguments)
  if (!args) return { result: toolResult({ error: '工具参数不是有效的 JSON 对象' }) }
  if (MUTATING_TOOLS.has(call.name)) {
    let prepared
    try {
      prepared = await prepareMutation(call.name, args)
    } catch (e) {
      return { result: toolResult({ error: String(e) }) }
    }
    if (prepared.error) return { result: toolResult({ error: prepared.error }) }
    if (['create_note', 'append_note', 'overwrite_note'].includes(call.name)) {
      toolState.saveAttempted = true
    }
    return { waiter: requestToolConfirm(prepared, targetMessages) }
  }
  try {
    const result = await runReadTool(call.name, args, toolSources)
    if (result == null) return { result: toolResult({ error: `未知工具：${call.name}` }) }
    if (call.name === 'image_search' && !result.error) toolState.imageSearched = true
    return { result: toolResult(result) }
  } catch (e) {
    return { result: toolResult({ error: String(e) }) }
  }
}

async function finishQueuedToolCall(call, waiter, toolSources, toolState) {
  const { approved, message: confirmMsg, result, error } = await waiter
  if (!approved) {
    if (confirmMsg) confirmMsg.status = 'cancelled'
    return toolResult({ error: '用户拒绝执行该操作', cancelled: true })
  }
  if (error) {
    if (confirmMsg) {
      confirmMsg.status = 'error'
      confirmMsg.resultText = error
    }
    return toolResult({ error })
  }
  if (confirmMsg) {
    confirmMsg.status = 'done'
    confirmMsg.resultText = mutationDoneText(call.name, result)
  }
  if (
    ['create_note', 'append_note', 'overwrite_note'].includes(call.name) &&
    result?.ok &&
    result.note_id != null
  ) {
    toolState.noteSaved = true
    const existing = toolSources.find((s) => s.id === result.note_id)
    if (existing) existing.title = result.title || existing.title || '未命名笔记'
    else toolSources.push({ id: result.note_id, title: result.title || '未命名笔记' })
  }
  return toolResult(result)
}

const cancelledMcpRequests = new Set()

export function cancelMcpWriteRequest(requestId) {
  if (!requestId) return
  const item = state.pendingWrites.find((w) => w.requestId === requestId)
  if (item) {
    settlePendingWriteRejected(item.id, '请求已取消', { silent: true })
    cancelledMcpRequests.delete(requestId)
    return
  }
  cancelledMcpRequests.add(requestId)
}

export async function handleMcpWriteRequest(payload) {
  const requestId = payload?.request_id
  if (!requestId) return
  const resolveResult = async (result) => {
    try {
      await api.resolveMcpWrite(requestId, result)
    } catch {}
  }
  const client = payload?.client || 'MCP 客户端'
  const tool = payload?.tool || ''
  const args = payload?.args && typeof payload.args === 'object' ? payload.args : {}
  const timeoutMs = Math.max(1000, Number(payload?.timeout_ms) || 120000)
  let prepared
  try {
    prepared = await prepareMutation(tool, args)
  } catch (e) {
    cancelledMcpRequests.delete(requestId)
    await resolveResult({ error: String(e) })
    return
  }
  if (cancelledMcpRequests.delete(requestId)) return
  if (!prepared || prepared.error) {
    await resolveResult({ error: prepared?.error || `未知工具：${tool}` })
    return
  }
  const { settled } = enqueuePendingWrite({
    id: `mcp-${requestId}`,
    source: 'mcp',
    client,
    tool,
    title: prepared.title || tool,
    message: `来源：${client}\n工具：${tool}\n\n${prepared.message}`,
    confirmText: prepared.confirmText || '确认执行',
    danger: Boolean(prepared.danger),
    requestId,
    timeoutMs,
    timeoutError: '等待确认超时，操作已取消',
    run: async () => {
      let claimed = false
      try {
        claimed = await api.claimMcpWrite(requestId)
      } catch {}
      if (!claimed) throw new Error('请求已超时或取消')
      return await prepared.execute()
    }
  })
  const outcome = await settled
  if (outcome.silent) return
  if (outcome.error) {
    await resolveResult({
      error: outcome.error,
      ...(outcome.cancelled ? { cancelled: true } : {})
    })
    return
  }
  await resolveResult(outcome.result)
}

export async function recallChatMessage(messageId) {
  if (state.chatLoading || state.chatCurrentId == null) return false
  const index = state.chatMessages.findIndex((m) => m.id === messageId)
  if (index < 0 || state.chatMessages[index].role !== 'user') return false
  if (state.chatMessages.slice(index + 1).some((m) => m.role === 'user')) return false
  const sid = state.chatCurrentId
  activeChatSessions.add(sid)
  syncChatLoading()
  let ok = false
  try {
    await api.truncateChatMessages(sid, messageId)
    if (state.chatCurrentId === sid && state.chatMessages[index]?.id === messageId) {
      state.chatMessages = state.chatMessages.slice(0, index)
    }
    await refreshChatSessions(true)
    ok = true
  } catch (e) {
    await alertDialog({ title: '撤回失败', message: String(e) })
  } finally {
    endChatSession(sid)
  }
  return ok
}

export async function editChatMessage(messageId, rawContent) {
  const content = (rawContent || '').trim()
  if (!content || state.chatLoading || state.chatCurrentId == null) return false
  const index = state.chatMessages.findIndex((m) => m.id === messageId)
  if (index < 0 || state.chatMessages[index].role !== 'user') return false
  if (await blockHiddenChatSources()) return false
  if (!(await flushPending())) return false
  const sid = state.chatCurrentId
  activeChatSessions.add(sid)
  syncChatLoading()
  try {
    await api.truncateChatMessages(sid, messageId)
    if (state.chatCurrentId === sid && state.chatMessages[index]?.id === messageId) {
      state.chatMessages = state.chatMessages.slice(0, index)
    }
    await refreshChatSessions(true)
  } catch (e) {
    await alertDialog({ title: '修改失败', message: String(e) })
    return false
  } finally {
    endChatSession(sid)
  }
  if (state.chatCurrentId !== sid) return false
  return await sendChatMessage(content)
}

let streamSeq = 0

function streamNow() {
  return typeof performance !== 'undefined' && typeof performance.now === 'function'
    ? performance.now()
    : Date.now()
}

function finishStreamThinking(streamMsg, startedAt) {
  if (!streamMsg || streamMsg.thinking_ms > 0) return
  streamMsg.thinking_ms = Math.max(1, Math.round(streamNow() - startedAt))
}

function pushStreamMessage(target) {
  target.push({
    id: `stream-${Date.now()}-${++streamSeq}`,
    role: 'assistant',
    content: '',
    reasoning: '',
    thinking_ms: 0,
    sources: [],
    streaming: true
  })
  return target[target.length - 1]
}

function removeStreamMessage(target, id) {
  const index = target.findIndex((m) => m.id === id)
  if (index >= 0) target.splice(index, 1)
}

function finalizeStreamMessage(target, streamMsg, message) {
  const index = streamMsg ? target.findIndex((m) => m.id === streamMsg.id) : -1
  if (index >= 0) {
    Object.assign(target[index], { reasoning: '' }, message, { streaming: false })
  } else {
    target.push(message)
  }
}

export async function sendChatMessage(rawQuestion) {
  const question = (rawQuestion || '').trim()
  if (!question || state.chatLoading) return false
  if (await blockHiddenChatSources()) return false
  let sid = state.chatCurrentId
  let messages = null
  try {
    if (sid == null) {
      if (creatingChatSession) return false
      creatingChatSession = true
      try {
        sid = await api.createChatSession('新对话')
      } catch (e) {
        await alertDialog({ title: '新建对话失败', message: String(e) })
        return false
      } finally {
        creatingChatSession = false
      }
      await refreshChatSessions()
      if (state.chatCurrentId == null) {
        state.chatCurrentId = sid
        state.chatMessages = []
      }
    }
    messages =
      sid === state.chatCurrentId
        ? state.chatMessages
        : chatLiveMessages.get(sid) || reactive([])
    activeChatSessions.add(sid)
    chatLiveMessages.set(sid, messages)
    syncChatLoading()
    removeMessagesWhere(messages, (m) => m.error)
    const priorUserMessages = messages.filter((m) => m.role === 'user').map((m) => m.content)
    let previous = priorUserMessages[priorUserMessages.length - 1] || ''
    if (previous && isFollowUpQuery(previous) && priorUserMessages.length > 1) {
      previous = priorUserMessages.slice(-2).join(' ')
    }
    const history = messages
      .filter((m) => (m.role === 'user' || m.role === 'assistant') && !m.error)
      .slice(-8)
      .map(({ role, content }) => ({ role, content }))
    const sessionBefore = state.chatSessions.find((s) => s.id === sid)
    const needsAiTitle =
      !sessionBefore || !(sessionBefore.title || '').trim() || sessionBefore.title === '新对话'
    const userId = await api.addChatMessage(sid, 'user', question, [])
    messages.push({ id: userId, role: 'user', content: question, sources: [] })
    await refreshChatSessions()
    if (needsAiTitle) {
      nameChatSession(sid, question, true).catch(() => {})
    }

    const hits = await retrieve(question, previous)
    const MAX_CHAT_CONTEXT_CHARS = 6000
    const includedHits = []
    let contextChars = 0
    for (const h of hits) {
      const body = h.snippet || (h.content || '').slice(0, 1800)
      const remainingChars = MAX_CHAT_CONTEXT_CHARS - contextChars
      if (remainingChars <= 0) break
      const snippet = body.length > remainingChars ? body.slice(0, remainingChars) : body
      includedHits.push({ ...h, snippet })
      contextChars += snippet.length + (h.title || '').length + 16
    }
    const noteSources = includedHits.map((h) => ({ id: h.id, title: h.title }))
    let userContent = question
    if (includedHits.length) {
      const ctx = includedHits
        .map(
          (h, i) =>
            `【${i + 1}】${h.title || '未命名笔记'}\n${h.snippet || (h.content || '').slice(0, 1800)}`
        )
        .join('\n\n')
      userContent = `以下是自动检索到的相关笔记片段（编号【1】…，来源会在回答下方展示）：\n\n${ctx}\n\n用户问题/任务：${question}`
    }
    const baseMessages = [
      { role: 'system', content: SYSTEM_PROMPT },
      ...history,
      { role: 'user', content: userContent }
    ]
    const working = baseMessages.map((m) => ({ ...m }))
    const sources = [...noteSources]
    const toolState = { noteSaved: false, saveAttempted: false, imageSearched: false }
    const writingIntent = isWritingRequest(question)
    const imageIntent = isImageRequest(question)
    let nudged = false
    let answer = ''
    let degraded = false
    let streamMsg = null
    const maxRounds = 6
    for (let round = 0; round < maxRounds; round++) {
      const roundStream = pushStreamMessage(messages)
      const roundStartedAt = streamNow()
      let res
      try {
        res = await api.aiChatTools(
          working,
          ASSISTANT_TOOLS,
          (delta) => {
            roundStream.content += delta
            finishStreamThinking(roundStream, roundStartedAt)
          },
          (delta) => {
            roundStream.reasoning += delta
          }
        )
        finishStreamThinking(roundStream, roundStartedAt)
      } catch (err) {
        removeStreamMessage(messages, roundStream.id)
        if (round === 0) {
          const fallback = pushStreamMessage(messages)
          const fallbackStartedAt = streamNow()
          try {
            answer = await api.aiChat(
              baseMessages,
              (delta) => {
                fallback.content += delta
                finishStreamThinking(fallback, fallbackStartedAt)
              },
              (delta) => {
                fallback.reasoning += delta
              }
            )
            finishStreamThinking(fallback, fallbackStartedAt)
          } catch (fallbackErr) {
            removeStreamMessage(messages, fallback.id)
            throw fallbackErr
          }
          streamMsg = fallback
          degraded = true
          break
        }
        throw err
      }
      const calls = Array.isArray(res?.tool_calls) ? res.tool_calls : []
      if (!calls.length) {
        if (
          (writingIntent || imageIntent) &&
          !toolState.noteSaved &&
          !toolState.saveAttempted &&
          !nudged
        ) {
          removeStreamMessage(messages, roundStream.id)
          if (res?.content) working.push({ role: 'assistant', content: res.content })
          let nudge =
            '请将你上面的内容写入应用内笔记：新建笔记用 create_note，若用户指定了已有笔记则用 append_note 或 overwrite_note。写入前会由用户确认；写入成功后简要说明保存到哪篇笔记，不要只在对话里输出全文。'
          if (imageIntent) {
            nudge += toolState.imageSearched
              ? ' 配图必须使用 image_search 返回的真实图片 URL，写成 ![说明](URL)；禁止空图片链接 ![]() 或占位符。'
              : ' 请先调用 image_search 搜索真实可用的图片 URL，再写入 Markdown 图片 ![说明](URL)；禁止空图片链接 ![]() 或占位符，找不到就明确说明。'
          }
          working.push({ role: 'user', content: nudge })
          nudged = true
          continue
        }
        answer = res?.content || roundStream.content || ''
        streamMsg = roundStream
        break
      }
      removeStreamMessage(messages, roundStream.id)
      const assistantMsg = {
        role: 'assistant',
        tool_calls: calls.map((c) => ({
          id: c.id,
          type: 'function',
          ...(c.thought_signature ? { thought_signature: c.thought_signature } : {}),
          function: { name: c.name, arguments: c.arguments || '{}' }
        }))
      }
      if (res.content) assistantMsg.content = res.content
      working.push(assistantMsg)
      const results = new Map()
      const queued = []
      for (const call of calls) {
        const out = await queueOrRunToolCall(call, sources, toolState, messages)
        if (out.waiter) queued.push({ call, waiter: out.waiter })
        else results.set(call.id, out.result)
      }
      for (const { call, waiter } of queued) {
        results.set(call.id, await finishQueuedToolCall(call, waiter, sources, toolState))
      }
      for (const call of calls) {
        working.push({ role: 'tool', tool_call_id: call.id, content: results.get(call.id) })
      }
    }
    if (!answer && !degraded) {
      const finalMsg = pushStreamMessage(messages)
      const finalStartedAt = streamNow()
      try {
        const finalRes = await api.aiChatTools(
          working,
          [],
          (delta) => {
            finalMsg.content += delta
            finishStreamThinking(finalMsg, finalStartedAt)
          },
          (delta) => {
            finalMsg.reasoning += delta
          }
        )
        finishStreamThinking(finalMsg, finalStartedAt)
        answer = finalRes?.content || finalMsg.content || ''
        streamMsg = finalMsg
      } catch {
        removeStreamMessage(messages, finalMsg.id)
      }
    }
    if (degraded) {
      answer += '\n\n（当前 AI 接口不支持工具调用，本次已降级为普通回答。）'
    }
    if (!answer) answer = '操作已完成。'
    const thinkingMs = streamMsg?.thinking_ms || 0
    const assistantId = await api.addChatMessage(sid, 'assistant', answer, sources, thinkingMs)
    finalizeStreamMessage(messages, streamMsg, {
      id: assistantId,
      role: 'assistant',
      content: answer,
      sources,
      thinking_ms: thinkingMs
    })
    await refreshChatSessions()
    return true
  } catch (e) {
    if (messages) {
      removeMessagesWhere(messages, (m) => m.streaming)
      messages.push({
        id: `err-${Date.now()}`,
        role: 'assistant',
        content: '出错了：' + String(e),
        error: true,
        sources: []
      })
    }
    await refreshChatSessions()
    return true
  } finally {
    endChatSession(sid)
  }
}

export async function refreshStudySessions() {
  try {
    state.studySessions = await api.listStudySessions()
  } catch (e) {
    await alertDialog({ title: '加载学习记录失败', message: String(e) })
    return false
  }
  if (state.studyCurrentId != null && !state.studySessions.some((s) => s.id === state.studyCurrentId)) {
    state.studyCurrentId = null
    state.studySession = null
    state.studyMessages = []
    state.studyHiddenNotice = ''
    syncStudyLoading()
  }
  const current = state.studySessions.find((s) => s.id === state.studyCurrentId)
  if (current) state.studySession = current
  return true
}

export async function openStudyNote(id) {
  if (!(await flushPending())) return false
  const seq = ++openSeq
  const backlinksPromise = api.backlinks(id).catch(() => [])
  let note
  try {
    note = await api.getNote(id)
  } catch (e) {
    if (seq === openSeq) await alertDialog({ title: '打开笔记失败', message: String(e) })
    return false
  }
  if (seq !== openSeq) return false
  if (!note) {
    if (state.currentId === id) {
      state.note = null
      state.currentId = null
      state.backlinks = []
    }
    return false
  }
  if (!findNote(id)) {
    await refreshTree()
    if (seq !== openSeq) return false
  }
  state.note = note
  state.currentId = id
  state.backlinks = []
  if (!state.openTabs.includes(id)) state.openTabs.push(id)
  let p = note.parent_id
  const seen = new Set([id])
  while (p != null && !seen.has(p)) {
    seen.add(p)
    state.expanded[p] = true
    p = findNote(p)?.parent_id ?? null
  }
  try {
    const backlinks = await backlinksPromise
    if (seq === openSeq) state.backlinks = backlinks
  } catch {
    if (seq === openSeq) state.backlinks = []
  }
  return true
}

export async function newStudyNote(parentId = null) {
  if (!(await flushPending())) return null
  let id
  try {
    id = await api.createNote(parentId, '未命名笔记', '')
  } catch (e) {
    await alertDialog({ title: '新建笔记失败', message: String(e) })
    return null
  }
  if (parentId != null) state.expanded[parentId] = true
  await refreshTree()
  const ok = await openStudyNote(id)
  return ok ? id : null
}

export async function selectStudySession(id) {
  const session = state.studySessions.find((s) => s.id === id)
  if (!session) return false
  if (!(await flushPending())) return false
  const seq = ++studySeq
  const prevId = state.studyCurrentId
  const prevMessages = state.studyMessages
  if (prevId != null && activeStudySessions.has(prevId)) {
    studyLiveMessages.set(prevId, prevMessages)
  }
  const cached = studyLiveMessages.get(id)
  let msgs
  if (cached) {
    msgs = cached
  } else {
    try {
      msgs = await api.listStudyMessages(id)
    } catch (e) {
      if (seq === studySeq) await alertDialog({ title: '加载学习记录失败', message: String(e) })
      return false
    }
    if (seq !== studySeq) return false
  }
  const opened = await openStudyNote(session.root_note_id)
  if (seq !== studySeq) return false
  if (!opened && findNote(session.root_note_id)) return false
  if (!opened) {
    openSeq++
    state.note = null
    state.currentId = null
    state.backlinks = []
  }
  state.studyCurrentId = id
  state.studySession = state.studySessions.find((s) => s.id === id) || session
  state.studyMessages = msgs
  state.studyHiddenNotice = ''
  syncStudyLoading()
  return true
}

async function generateStudyNoteTitle(topic, goal) {
  try {
    const answer = await api.aiChat([
      {
        role: 'system',
        content:
          '你负责为学习笔记起一个自然、简短的名称（文件名），像用户给自己的笔记随手取的标题。' +
          '优先用具体主题、问题或关键词，口语一点；不要套“XX学习笔记”“XX教程”“XX指南”“XX研究报告”这类空泛正式的模板名，除非主题本身就需要。' +
          '只输出笔记名，不要解释、不要引号、不要编号，最多 20 个字。'
      },
      {
        role: 'user',
        content: `学习内容：${topic}${goal ? `\n学习目标：${goal}` : ''}\n请生成一个不超过 20 字的学习笔记文件名。`
      }
    ])
    return cleanNoteTitle(answer, topic)
  } catch {
    return cleanNoteTitle(topic, '学习笔记')
  }
}

export async function createStudySession({ title, goal = '', rootNoteId = null }) {
  const trimmed = (title || '').trim()
  const trimmedGoal = (goal || '').trim()
  if (!trimmed) return null
  if (!(await flushPending())) return null
  const fallbackTitle = cleanNoteTitle(trimmed, '学习笔记')
  const needsNoteTitle = rootNoteId == null
  let rootId = rootNoteId
  if (rootId == null) {
    try {
      rootId = await api.createNote(null, fallbackTitle, '')
    } catch (e) {
      await alertDialog({ title: '新建学习笔记失败', message: String(e) })
      return null
    }
  }
  let id
  try {
    id = await api.createStudySession(trimmed, trimmedGoal, rootId, true)
  } catch (e) {
    await alertDialog({ title: '新建学习失败', message: String(e) })
    if (needsNoteTitle) {
      try {
        await api.deleteNote(rootId)
        await refreshTree()
      } catch {}
    }
    return null
  }
  await refreshTree()
  await refreshStudySessions()
  await selectStudySession(id)
  startStudy().catch(() => {})
  if (needsNoteTitle) {
    const targetRoot = rootId
    generateStudyNoteTitle(trimmed, trimmedGoal)
      .then(async (aiTitle) => {
        if (!aiTitle || aiTitle === fallbackTitle) return
        const meta = state.flat.find((n) => n.id === targetRoot)
        if (!meta || meta.title !== fallbackTitle) return
        if (state.note?.id === targetRoot && state.note.title !== fallbackTitle) return
        await renameNote(targetRoot, aiTitle, true)
      })
      .catch(() => {})
  }
  return id
}

export async function renameStudySession(id, title) {
  const trimmed = (title || '').trim()
  if (!trimmed) return false
  try {
    await api.renameStudySession(id, trimmed)
  } catch (e) {
    await alertDialog({ title: '重命名失败', message: String(e) })
    return false
  }
  await refreshStudySessions()
  return true
}

export async function deleteStudySession(id) {
  if (activeStudySessions.has(id)) return false
  const wasCurrent = state.studyCurrentId === id
  if (wasCurrent && !(await flushPending())) return false
  try {
    await api.deleteStudySession(id)
  } catch (e) {
    await alertDialog({ title: '删除学习记录失败', message: String(e) })
    return false
  }
  await refreshStudySessions()
  if (wasCurrent) {
    state.studyCurrentId = null
    state.studySession = null
    state.studyMessages = []
    state.studyHiddenNotice = ''
    syncStudyLoading()
    const next = state.studySessions[0]
    if (next) await selectStudySession(next.id)
  }
  return true
}

export async function repairStudyNote(sessionId) {
  const session = state.studySessions.find((s) => s.id === sessionId) || state.studySession
  if (!session) return false
  if (!(await flushPending())) return false
  let noteId
  try {
    noteId = await api.createNote(null, session.title || '学习笔记', '')
  } catch (e) {
    await alertDialog({ title: '新建学习笔记失败', message: String(e) })
    return false
  }
  try {
    await api.setStudyRootNote(sessionId, noteId)
  } catch (e) {
    await alertDialog({ title: '关联笔记失败', message: String(e) })
    try {
      await api.deleteNote(noteId)
      await refreshTree()
    } catch {}
    return false
  }
  await refreshTree()
  await refreshStudySessions()
  return await openStudyNote(noteId)
}

function studyRootIsHidden(session) {
  if (!session) return false
  const root = state.flat.find((n) => n.id === session.root_note_id)
  return Boolean(root && !root.ai_visible)
}

async function blockHiddenStudy(session) {
  if (!studyRootIsHidden(session)) return false
  await alertDialog({
    title: '学习根笔记已对 AI 隐藏',
    message: '该学习记录关联的根笔记已对 AI 隐藏，无法继续请求 AI。请取消隐藏该笔记，或删除此学习记录后新建学习。'
  })
  return true
}

function buildStudyRequest({ session, notesContext, webResults, history, userContent }) {
  let ctx = `\n\n【本次学习】\n主题：${session.title}\n学习目标：${session.goal || '未指定'}\n当前学习进度：${clampStudyProgress(session.progress)}%（请本轮重新评估并输出新进度）`
  ctx += `\n\n【用户的学习笔记（根笔记及所有子笔记，只读，不能修改）】\n${notesContext || '（暂无笔记内容）'}`
  if (webResults?.length) {
    ctx +=
      '\n\n【联网搜索结果（按编号引用，仅作可靠依据）】\n' +
      webResults
        .map(
          (r, i) =>
            `[${i + 1}] ${r.title || r.url}\n${r.url}\n${r.snippet || ''}\n${(r.content || '').slice(0, 1200)}`
        )
        .join('\n\n')
  }
  return [
    { role: 'system', content: STUDY_SYSTEM_PROMPT + ctx },
    ...history,
    { role: 'user', content: userContent }
  ]
}

async function studyAiReply({ session, sid, history, userContent, searchQuery, messages }) {
  let notesContext = ''
  let rootHidden = false
  try {
    const ctx = await api.studyNotesContext(session.root_note_id)
    if (ctx?.root_hidden) {
      rootHidden = true
      if (state.studyCurrentId === sid) state.studyHiddenNotice = ''
    } else {
      notesContext = ctx?.content || ''
      if (state.studyCurrentId === sid) {
        state.studyHiddenNotice = ctx?.hidden_excluded
          ? `已排除 ${ctx.hidden_excluded} 篇对 AI 隐藏的笔记`
          : ''
      }
    }
  } catch {}
  if (rootHidden) throw new Error('学习根笔记已对 AI 隐藏')
  // 导学始终联网搜索，不受旧会话 web_search 标记影响；搜索失败时静默降级。
  let webResults = []
  try {
    webResults = await api.webSearch(searchQuery)
  } catch {}
  const requestMessages = buildStudyRequest({
    session,
    notesContext,
    webResults,
    history,
    userContent
  })
  const streamMsg = pushStreamMessage(messages)
  const startedAt = streamNow()
  let answer
  try {
    answer = await api.aiChat(
      requestMessages,
      (delta) => {
        streamMsg.content += delta
        finishStreamThinking(streamMsg, startedAt)
        const liveProgress = findStudyProgress(streamMsg.content)
        if (
          liveProgress != null &&
          state.studyCurrentId === sid &&
          state.studySession?.id === sid
        ) {
          state.studySession.progress = liveProgress
        }
      },
      (delta) => {
        streamMsg.reasoning += delta
      }
    )
    finishStreamThinking(streamMsg, startedAt)
  } catch (e) {
    removeStreamMessage(messages, streamMsg.id)
    throw e
  }
  const sources = (webResults || [])
    .slice(0, 4)
    .filter((r) => r.url)
    .map((r) => ({ title: r.title || r.url, url: r.url }))
  const parsed = extractStudyProgress(answer, session.progress || 0)
  answer = parsed.content
  const progress = parsed.progress
  if (state.studyCurrentId === sid && state.studySession?.id === sid) {
    state.studySession.progress = progress
  }
  const assistantId = await api.addStudyMessage(
    sid,
    'assistant',
    answer,
    sources,
    streamMsg.thinking_ms || 0,
    progress
  )
  return { assistantId, answer, sources, streamMsg, progress }
}

export async function startStudy() {
  const session = state.studySession
  if (!session || state.studyLoading) return false
  if (await blockHiddenStudy(session)) return false
  if (state.studyMessages.some((m) => !m.error)) return false
  const sid = session.id
  const messages = state.studyMessages
  activeStudySessions.add(sid)
  studyLiveMessages.set(sid, messages)
  syncStudyLoading()
  if (!(await flushPending())) {
    endStudySession(sid)
    return false
  }
  removeMessagesWhere(messages, (m) => m.error)
  try {
    const userContent = `请开始本次学习。主题：${session.title}。${
      session.goal ? `我的目标：${session.goal}。` : ''
    }请先用 2–3 句给出本次学习路线图，再直接讲清第一个核心概念并配一个直觉解释或例子，最后可选一个低压力确认问题；不要一次讲太多，也不要求我立刻回答。`
    const { assistantId, answer, sources, streamMsg, progress } = await studyAiReply({
      session,
      sid,
      history: [],
      userContent,
      searchQuery: `${session.title} ${session.goal || ''}`.trim(),
      messages
    })
    finalizeStreamMessage(messages, streamMsg, {
      id: assistantId,
      role: 'assistant',
      content: answer,
      sources,
      thinking_ms: streamMsg?.thinking_ms || 0
    })
    if (state.studyCurrentId === sid && state.studySession?.id === sid) {
      state.studySession.progress = progress
    }
    await refreshStudySessions()
    return true
  } catch (e) {
    removeMessagesWhere(messages, (m) => m.streaming)
    messages.push({
      id: `err-${Date.now()}`,
      role: 'assistant',
      content: '出错了：' + String(e),
      error: true,
      sources: []
    })
    await refreshStudySessions()
    return true
  } finally {
    endStudySession(sid)
  }
}

export async function recallStudyMessage(messageId) {
  if (state.studyLoading || state.studyCurrentId == null) return false
  const index = state.studyMessages.findIndex((m) => m.id === messageId)
  if (index < 0 || state.studyMessages[index].role !== 'user') return false
  if (state.studyMessages.slice(index + 1).some((m) => m.role === 'user')) return false
  const sid = state.studyCurrentId
  activeStudySessions.add(sid)
  syncStudyLoading()
  let ok = false
  try {
    await api.truncateStudyMessages(sid, messageId)
    if (state.studyCurrentId === sid && state.studyMessages[index]?.id === messageId) {
      state.studyMessages = state.studyMessages.slice(0, index)
    }
    await refreshStudySessions()
    ok = true
  } catch (e) {
    await alertDialog({ title: '撤回失败', message: String(e) })
  } finally {
    endStudySession(sid)
  }
  return ok
}

export async function editStudyMessage(messageId, rawContent) {
  const content = (rawContent || '').trim()
  if (!content || state.studyLoading || state.studyCurrentId == null) return false
  if (await blockHiddenStudy(state.studySession)) return false
  const index = state.studyMessages.findIndex((m) => m.id === messageId)
  if (index < 0 || state.studyMessages[index].role !== 'user') return false
  if (!(await flushPending())) return false
  const sid = state.studyCurrentId
  activeStudySessions.add(sid)
  syncStudyLoading()
  try {
    await api.truncateStudyMessages(sid, messageId)
    if (state.studyCurrentId === sid && state.studyMessages[index]?.id === messageId) {
      state.studyMessages = state.studyMessages.slice(0, index)
    }
    await refreshStudySessions()
  } catch (e) {
    await alertDialog({ title: '修改失败', message: String(e) })
    return false
  } finally {
    endStudySession(sid)
  }
  if (state.studyCurrentId !== sid) return false
  return await sendStudyMessage(content)
}

export async function sendStudyMessage(rawText) {
  const content = (rawText || '').trim()
  if (!content || state.studyLoading || !state.studySession) return false
  if (await blockHiddenStudy(state.studySession)) return false
  const session = state.studySession
  const sid = state.studyCurrentId
  const messages = state.studyMessages
  activeStudySessions.add(sid)
  studyLiveMessages.set(sid, messages)
  syncStudyLoading()
  if (!(await flushPending())) {
    endStudySession(sid)
    return false
  }
  removeMessagesWhere(messages, (m) => m.error)
  const history = messages.slice(-16).map(({ role, content }) => ({ role, content }))
  try {
    const userId = await api.addStudyMessage(sid, 'user', content, [])
    messages.push({ id: userId, role: 'user', content, sources: [] })
    const searchQuery = `${session.title} ${content}`.trim()
    const { assistantId, answer, sources, streamMsg, progress } = await studyAiReply({
      session,
      sid,
      history,
      userContent: content,
      searchQuery,
      messages
    })
    finalizeStreamMessage(messages, streamMsg, {
      id: assistantId,
      role: 'assistant',
      content: answer,
      sources,
      thinking_ms: streamMsg?.thinking_ms || 0
    })
    if (state.studyCurrentId === sid && state.studySession?.id === sid) {
      state.studySession.progress = progress
    }
    await refreshStudySessions()
    return true
  } catch (e) {
    removeMessagesWhere(messages, (m) => m.streaming)
    messages.push({
      id: `err-${Date.now()}`,
      role: 'assistant',
      content: '出错了：' + String(e),
      error: true,
      sources: []
    })
    await refreshStudySessions()
    return true
  } finally {
    endStudySession(sid)
  }
}

export async function init() {
  let saved = null
  try {
    saved = JSON.parse(localStorage.getItem('notable.session') || 'null')
  } catch {}
  await refreshTree()
  if (saved && typeof saved === 'object' && !Array.isArray(saved)) {
    const savedTabs = Array.isArray(saved.tabs) ? saved.tabs : []
    const tabs = savedTabs.filter(noteExists)
    state.openTabs = tabs
    const target =
      saved.currentId && tabs.includes(saved.currentId) ? saved.currentId : tabs[tabs.length - 1]
    if (target != null) {
      await openNote(target)
      return
    }
    // 之前有标签但都被删了，退回最近一篇；之前就是零标签则保持空会话。
    if (savedTabs.length && state.flat.length) await openNote(state.flat[0].id)
    return
  }
  if (state.flat.length) await openNote(state.flat[0].id)
}

const CLOUD_DIRTY_KEY = 'notable.cloudDirty'
let cloudSyncInitialized = false
let cloudBackupTimer = null
let cloudRetryTimer = null
let cloudInitTimer = null
let cloudInterval = null
let cloudSyncing = false
let cloudPending = false
let cloudRevision = 0
let cloudSession = 0
let cloudSessionKey = ''

function readCloudDirty() {
  try {
    return localStorage.getItem(CLOUD_DIRTY_KEY) === '1'
  } catch {
    return false
  }
}

function writeCloudDirty(dirty) {
  state.cloudSync.dirty = Boolean(dirty)
  try {
    if (dirty) localStorage.setItem(CLOUD_DIRTY_KEY, '1')
    else localStorage.removeItem(CLOUD_DIRTY_KEY)
  } catch {}
}

function scheduleCloudBackup(delay = 2500) {
  if (!state.cloudSync.logged_in) return
  clearTimeout(cloudBackupTimer)
  cloudBackupTimer = setTimeout(() => {
    cloudBackupTimer = null
    runCloudBackup()
  }, delay)
}

function ensureCloudBackground() {
  if (!cloudInterval) {
    cloudInterval = setInterval(() => {
      if (state.cloudSync.logged_in) runCloudBackup()
    }, 60 * 1000)
  }
  if (typeof window !== 'undefined' && !ensureCloudBackground.bound) {
    ensureCloudBackground.bound = true
    window.addEventListener('online', () => {
      if (state.cloudSync.logged_in) runCloudBackup()
    })
    window.addEventListener('focus', () => {
      if (state.cloudSync.logged_in) runCloudBackup()
    })
    document.addEventListener('visibilitychange', () => {
      if (document.visibilityState === 'visible' && state.cloudSync.logged_in) runCloudBackup()
    })
  }
}

export function markCloudDirty() {
  cloudRevision++
  writeCloudDirty(true)
  if (state.cloudSync.logged_in) scheduleCloudBackup()
}

export async function refreshCloudSync() {
  try {
    const status = await api.cloudStatus()
    state.cloudSync.logged_in = Boolean(status.logged_in)
    state.cloudSync.server_url = status.server_url || ''
    state.cloudSync.email = status.email || ''
    state.cloudSync.last_backup_at = status.last_backup_at || 0
    const nextSessionKey = status.logged_in
      ? `${state.cloudSync.server_url}|${state.cloudSync.email}`
      : ''
    if (nextSessionKey !== cloudSessionKey) {
      cloudSessionKey = nextSessionKey
      cloudSession++
      cloudPending = false
    }
    if (!status.logged_in) {
      state.cloudSync.status = 'idle'
      state.cloudSync.error = ''
      state.cloudSync.conflicts = 0
      clearTimeout(cloudBackupTimer)
      cloudBackupTimer = null
      clearTimeout(cloudRetryTimer)
      cloudRetryTimer = null
    } else {
      ensureCloudBackground()
      scheduleCloudBackup(1500)
    }
    return status
  } catch (e) {
    state.cloudSync.error = String(e)
    return null
  }
}

export async function initCloudSync() {
  if (cloudSyncInitialized) return
  writeCloudDirty(readCloudDirty())
  const status = await refreshCloudSync()
  if (status) {
    cloudSyncInitialized = true
    clearTimeout(cloudInitTimer)
    cloudInitTimer = null
    return
  }
  clearTimeout(cloudInitTimer)
  cloudInitTimer = setTimeout(() => {
    cloudInitTimer = null
    initCloudSync()
  }, 15000)
}

export async function runCloudBackup(manual = false) {
  if (!state.cloudSync.logged_in) {
    if (manual) state.cloudSync.error = '请先登录云服务'
    return false
  }
  if (cloudSyncing) {
    cloudPending = true
    return false
  }
  if (hasPendingChanges()) {
    if (!manual) {
      scheduleCloudBackup(5000)
      return false
    }
    if (!(await flushPending())) {
      state.cloudSync.status = 'error'
      state.cloudSync.error = '当前笔记保存失败，无法同步'
      return false
    }
  }
  cloudSyncing = true
  const revision = cloudRevision
  const session = cloudSession
  state.cloudSync.status = 'syncing'
  state.cloudSync.error = ''
  clearTimeout(cloudRetryTimer)
  cloudRetryTimer = null
  try {
    const result = await api.cloudSync(manual)
    if (session !== cloudSession) return false
    state.cloudSync.last_backup_at = result.last_backup_at || Date.now()
    state.cloudSync.conflicts = result.conflicts || 0
    if (cloudRevision === revision) writeCloudDirty(false)
    if (result.applied) {
      await refreshTree()
      await refreshBoards()
      if (!hasPendingChanges()) await reloadCurrentNote()
      if (session !== cloudSession) return false
    }
    state.cloudSync.status = 'synced'
    if (cloudRevision !== revision) cloudPending = true
    return true
  } catch (e) {
    if (session !== cloudSession) return false
    state.cloudSync.status = 'error'
    state.cloudSync.error = String(e)
    cloudRetryTimer = setTimeout(() => {
      cloudRetryTimer = null
      if (state.cloudSync.logged_in) runCloudBackup()
    }, 30000)
    return false
  } finally {
    cloudSyncing = false
    if (cloudPending) {
      cloudPending = false
      if (cloudRevision !== revision || state.cloudSync.dirty) scheduleCloudBackup(500)
    }
  }
}

api.setContentMutationListener(markCloudDirty)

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

watch(
  () => [state.graphShowParents, state.graphShowIsolated, state.graphAnimate],
  () => {
    try {
      localStorage.setItem(
        'notable.graphSettings',
        JSON.stringify({
          showParents: state.graphShowParents,
          showIsolated: state.graphShowIsolated,
          animate: state.graphAnimate
        })
      )
    } catch {}
  }
)

watch(
  () => state.autoSave,
  (on) => {
    try {
      localStorage.setItem('notable.autoSave', on ? '1' : '0')
    } catch {}
  }
)
watch(
  () => state.autoSaveDelay,
  (ms) => {
    try {
      localStorage.setItem('notable.autoSaveDelay', String(ms))
    } catch {}
  }
)
