import { reactive } from 'vue'
import * as api from './lib/api'
import { alertDialog } from './dialog'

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
  renamingId: null,
  renameDraft: '',
  boards: [],
  boardId: null,
  boardData: null,
  trash: [],
  aiConfig: { base_url: '', model: '', has_key: false }
})

function buildTree(flat) {
  const map = new Map()
  for (const n of flat) map.set(n.id, { ...n, children: [] })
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

export async function refreshTree() {
  state.flat = await api.listTree()
  state.tree = buildTree(state.flat)
  state.trash = await api.listTrash()
  state.openTabs = state.openTabs.filter((id) => state.flat.some((n) => n.id === id))
  if (state.currentId && !state.flat.some((n) => n.id === state.currentId)) {
    state.note = null
    state.currentId = null
  }
}

export async function refreshBoards() {
  state.boards = await api.listBoards()
  if (!state.boardId && state.boards.length) state.boardId = state.boards[0].id
}

export async function loadBoard(id) {
  state.boardId = id
  state.boardData = await api.boardData(id)
}

export async function openNote(id, keepView = false) {
  const note = await api.getNote(id)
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
  state.backlinks = await api.backlinks(id)
  // 展开所有祖先，保证侧栏能看到当前笔记
  let p = note.parent_id
  while (p != null) {
    state.expanded[p] = true
    const meta = state.flat.find((n) => n.id === p)
    p = meta ? meta.parent_id : null
  }
}

export async function closeTab(id) {
  const idx = state.openTabs.indexOf(id)
  if (idx < 0) return
  state.openTabs.splice(idx, 1)
  if (state.currentId !== id) return
  const next = state.openTabs[idx] ?? state.openTabs[idx - 1]
  if (next != null) {
    await openNote(next, true)
  } else {
    state.note = null
    state.currentId = null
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
  await api.updateNote(p.id, p.title, p.content)
  const meta = state.flat.find((x) => x.id === p.id)
  if (meta && meta.title !== p.title) {
    meta.title = p.title
    state.tree = buildTree(state.flat)
  }
}

export async function renameNote(id, title) {
  const note = await api.getNote(id)
  if (!note) return
  await api.updateNote(id, title, note.content)
  const meta = state.flat.find((n) => n.id === id)
  if (meta) meta.title = title
  if (state.note?.id === id) state.note.title = title
  state.tree = buildTree(state.flat)
}

export async function removeNote(id) {
  await api.deleteNote(id)
  if (state.currentId === id) {
    state.note = null
    state.currentId = null
  }
  await refreshTree()
  if (state.currentId && !state.flat.some((n) => n.id === state.currentId)) {
    state.note = null
    state.currentId = null
  }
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
  if (state.flat.length) await openNote(state.flat[0].id)
}
