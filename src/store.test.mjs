import test from 'node:test'
import assert from 'node:assert/strict'

const lsData = new Map()
globalThis.localStorage = {
  getItem: (k) => (lsData.has(k) ? lsData.get(k) : null),
  setItem: (k, v) => lsData.set(k, String(v)),
  removeItem: (k) => lsData.delete(k),
  clear: () => lsData.clear()
}

const invokeLog = []
let backend = null
globalThis.window = {
  __TAURI_INTERNALS__: {
    invoke: async (cmd, args = {}) => {
      invokeLog.push({ cmd, args })
      return backend.handle(cmd, args)
    }
  }
}

function makeBackend() {
  const data = {
    notes: new Map(),
    boards: new Map(),
    columns: new Map(),
    cards: new Map(),
    settings: new Map(),
    chatSessions: new Map(),
    chatMessages: [],
    studySessions: new Map(),
    studyMessages: [],
    nextId: 1,
    clock: 1,
    deletedSeq: 1
  }
  const nextId = () => data.nextId++
  const nextTime = () => data.clock++
  const active = (id) => {
    const n = data.notes.get(id)
    return n && !n.deleted ? n : null
  }
  const meta = (n) => ({
    id: n.id,
    parent_id: n.parent_id,
    title: n.title,
    updated_at: n.updated_at,
    board_only: !!n.board_only
  })
  const noteOut = (n) => ({
    id: n.id,
    parent_id: n.parent_id,
    title: n.title,
    content: n.content,
    updated_at: n.updated_at
  })
  const sortedCards = (columnId) =>
    [...data.cards.values()]
      .filter((c) => c.column_id === columnId)
      .sort((a, b) => a.position - b.position || a.id - b.id)
  const sortedColumns = (boardId) =>
    [...data.columns.values()]
      .filter((c) => c.board_id === boardId)
      .sort((a, b) => a.position - b.position || a.id - b.id)
  const childrenOf = (id) => [...data.notes.values()].filter((n) => n.parent_id === id)
  const activeSubtree = (id) => {
    const out = []
    const walk = (nid) => {
      const n = data.notes.get(nid)
      if (!n || n.deleted) return
      out.push(nid)
      for (const c of childrenOf(nid)) walk(c.id)
    }
    walk(id)
    return out
  }
  const allSubtree = (id) => {
    const out = []
    const walk = (nid) => {
      const n = data.notes.get(nid)
      if (!n) return
      out.push(nid)
      for (const c of childrenOf(nid)) walk(c.id)
    }
    walk(id)
    return out
  }
  const promoteOrphans = () => {
    const used = new Set([...data.cards.values()].map((c) => c.note_id))
    for (const n of data.notes.values()) if (n.board_only && !used.has(n.id)) n.board_only = false
  }
  const purgeOrphanCards = () => {
    for (const [id, c] of [...data.cards]) if (!data.notes.has(c.note_id)) data.cards.delete(id)
  }
  const parseLinks = (content) => {
    const ids = new Set()
    let rest = content || ''
    while (true) {
      const pos = rest.indexOf('](note:')
      if (pos < 0) break
      const after = rest.slice(pos + 7)
      const m = /^\d+/.exec(after)
      if (m && m[0].length <= 18) ids.add(Number(m[0]))
      rest = after
    }
    return [...ids].sort((a, b) => a - b)
  }
  const refreshLinks = (note) => {
    note._links = parseLinks(note.content)
  }

  const api = {
    data,
    reset() {
      Object.assign(data, {
        notes: new Map(),
        boards: new Map(),
        columns: new Map(),
        cards: new Map(),
        settings: new Map(),
        chatSessions: new Map(),
        chatMessages: [],
        studySessions: new Map(),
        studyMessages: [],
        nextId: 1,
        clock: 1,
        deletedSeq: 1
      })
    },
    seedNote(title, parentId = null, opts = {}) {
      const id = nextId()
      const n = {
        id,
        parent_id: parentId,
        title,
        content: opts.content || '',
        updated_at: nextTime(),
        board_only: !!opts.board_only,
        deleted: false,
        trash_root: null
      }
      refreshLinks(n)
      data.notes.set(id, n)
      return id
    },
    seedBoard(name) {
      const id = nextId()
      data.boards.set(id, { id, name, position: data.boards.size })
      return id
    },
    seedColumn(boardId, name) {
      const id = nextId()
      const pos = sortedColumns(boardId).length
      data.columns.set(id, { id, board_id: boardId, name, position: pos })
      return id
    },
    seedCard(columnId, noteId) {
      const id = nextId()
      const pos = sortedCards(columnId).length
      data.cards.set(id, { id, column_id: columnId, note_id: noteId, position: pos })
      return id
    },
    handle(cmd, a) {
      switch (cmd) {
        case 'list_tree':
          return [...data.notes.values()]
            .filter((n) => !n.deleted)
            .sort((x, y) => y.updated_at - x.updated_at)
            .map(meta)
        case 'get_note': {
          const n = active(a.id)
          return n ? noteOut(n) : null
        }
        case 'create_note': {
          const id = nextId()
          const n = {
            id,
            parent_id: a.parentId ?? null,
            title: a.title,
            content: a.content ?? '',
            updated_at: nextTime(),
            board_only: false,
            deleted: false,
            trash_root: null,
            _links: []
          }
          refreshLinks(n)
          data.notes.set(id, n)
          return id
        }
        case 'create_board_note': {
          const col = data.columns.get(a.columnId)
          if (!col) throw new Error('column not found')
          const id = nextId()
          data.notes.set(id, {
            id,
            parent_id: null,
            title: '新任务',
            content: '',
            updated_at: nextTime(),
            board_only: true,
            deleted: false,
            trash_root: null,
            _links: []
          })
          const cardId = nextId()
          data.cards.set(cardId, {
            id: cardId,
            column_id: a.columnId,
            note_id: id,
            position: sortedCards(a.columnId).length
          })
          return id
        }
        case 'update_note': {
          const n = data.notes.get(a.id)
          if (n) {
            n.title = a.title
            n.content = a.content
            n.updated_at = nextTime()
            refreshLinks(n)
          }
          return null
        }
        case 'rename_note': {
          const n = data.notes.get(a.id)
          if (n) {
            n.title = a.title
            n.updated_at = nextTime()
          }
          return null
        }
        case 'move_note': {
          const n = data.notes.get(a.id)
          if (n) {
            n.parent_id = a.parentId ?? null
            n.updated_at = nextTime()
          }
          return null
        }
        case 'delete_note': {
          for (const id of activeSubtree(a.id)) {
            const n = data.notes.get(id)
            n.deleted = true
            n.trash_root = a.id
            n.deletedSeq = data.deletedSeq++
          }
          return null
        }
        case 'list_trash':
          return [...data.notes.values()]
            .filter((n) => n.deleted && n.id === n.trash_root)
            .sort((x, y) => y.deletedSeq - x.deletedSeq)
            .map(meta)
        case 'restore_note': {
          const ids = [...data.notes.values()].filter((n) => n.trash_root === a.id).map((n) => n.id)
          const selected = new Set(ids)
          for (const id of ids) {
            const n = data.notes.get(id)
            n.deleted = false
            n.trash_root = null
            if (
              n.parent_id != null &&
              !selected.has(n.parent_id) &&
              data.notes.get(n.parent_id)?.deleted
            ) {
              n.parent_id = null
            }
          }
          return null
        }
        case 'delete_forever': {
          const sub = allSubtree(a.id)
            .map((id) => data.notes.get(id))
            .filter(Boolean)
          for (const n of sub) {
            if (n.id !== a.id && (!n.deleted || n.trash_root !== a.id)) n.parent_id = null
          }
          const toDelete = new Set()
          const walk = (id) => {
            if (toDelete.has(id)) return
            const n = data.notes.get(id)
            if (!n) return
            toDelete.add(id)
            for (const c of childrenOf(id)) walk(c.id)
          }
          walk(a.id)
          for (const id of toDelete) data.notes.delete(id)
          purgeOrphanCards()
          return null
        }
        case 'empty_trash': {
          const roots = [...data.notes.values()]
            .filter((n) => n.deleted && n.id === n.trash_root)
            .map((n) => n.id)
          for (const root of roots) {
            for (const id of allSubtree(root)) data.notes.delete(id)
          }
          purgeOrphanCards()
          return null
        }
        case 'backlinks':
          return [...data.notes.values()]
            .filter((n) => !n.deleted && (n._links || []).includes(a.id))
            .sort((x, y) => y.updated_at - x.updated_at)
            .map(meta)
        case 'list_boards':
          return [...data.boards.values()]
            .sort((x, y) => x.position - y.position || x.id - y.id)
            .map((b) => ({ id: b.id, name: b.name }))
        case 'create_board': {
          const id = nextId()
          data.boards.set(id, { id, name: a.name, position: data.boards.size })
          return id
        }
        case 'rename_board': {
          const b = data.boards.get(a.id)
          if (b) b.name = a.name
          return null
        }
        case 'delete_board': {
          const cols = [...data.columns.values()]
            .filter((c) => c.board_id === a.id)
            .map((c) => c.id)
          for (const cid of cols) {
            for (const [cardId, c] of [...data.cards])
              if (c.column_id === cid) data.cards.delete(cardId)
            data.columns.delete(cid)
          }
          data.boards.delete(a.id)
          promoteOrphans()
          return null
        }
        case 'board_data': {
          const columns = sortedColumns(a.boardId).map((c) => ({ ...c }))
          const colIds = new Set(columns.map((c) => c.id))
          const cards = [...data.cards.values()]
            .filter((c) => colIds.has(c.column_id) && active(c.note_id))
            .sort((x, y) => x.position - y.position || x.id - y.id)
            .map((c) => ({ ...c, title: data.notes.get(c.note_id).title }))
          return { columns, cards }
        }
        case 'create_column': {
          const id = nextId()
          data.columns.set(id, {
            id,
            board_id: a.boardId,
            name: a.name,
            position: sortedColumns(a.boardId).length
          })
          return id
        }
        case 'rename_column': {
          const c = data.columns.get(a.id)
          if (c) c.name = a.name
          return null
        }
        case 'delete_column': {
          for (const [cardId, c] of [...data.cards])
            if (c.column_id === a.id) data.cards.delete(cardId)
          data.columns.delete(a.id)
          promoteOrphans()
          return null
        }
        case 'create_card': {
          const id = nextId()
          data.cards.set(id, {
            id,
            column_id: a.columnId,
            note_id: a.noteId,
            position: sortedCards(a.columnId).length
          })
          return id
        }
        case 'move_card': {
          const card = data.cards.get(a.cardId)
          if (!card) throw new Error('card not found')
          if (!data.columns.has(a.columnId)) throw new Error('column not found')
          const oldColumn = card.column_id
          const ids = sortedCards(a.columnId)
            .filter((c) => c.id !== card.id)
            .map((c) => c.id)
          let index = ids.length
          if (a.beforeCardId != null) {
            const pos = ids.indexOf(a.beforeCardId)
            if (pos >= 0) index = pos
          }
          ids.splice(index, 0, card.id)
          card.column_id = a.columnId
          ids.forEach((id, pos) => {
            data.cards.get(id).position = pos
          })
          if (oldColumn !== a.columnId) {
            sortedCards(oldColumn).forEach((c, pos) => {
              c.position = pos
            })
          }
          return null
        }
        case 'delete_card': {
          data.cards.delete(a.id)
          promoteOrphans()
          return null
        }
        case 'graph_data': {
          const nodes = [...data.notes.values()]
            .filter((n) => !n.deleted)
            .map((n) => ({
              id: n.id,
              title: n.title,
              parent_id: n.parent_id,
              board_only: !!n.board_only,
              created_at: n.created_at ?? n.updated_at ?? 0
            }))
          const links = []
          for (const n of data.notes.values()) {
            if (n.deleted) continue
            for (const to of n._links || []) {
              const target = data.notes.get(to)
              if (target && !target.deleted) links.push({ source: n.id, target: to })
            }
          }
          return { nodes, links }
        }
        case 'list_chat_sessions':
          return [...data.chatSessions.values()]
            .sort((x, y) => y.updated_at - x.updated_at || y.id - x.id)
            .map((s) => ({ ...s }))
        case 'create_chat_session': {
          const id = nextId()
          const now = nextTime()
          data.chatSessions.set(id, { id, title: a.title, created_at: now, updated_at: now })
          return id
        }
        case 'rename_chat_session': {
          const s = data.chatSessions.get(a.id)
          if (s) s.title = a.title
          return null
        }
        case 'delete_chat_session': {
          data.chatSessions.delete(a.id)
          data.chatMessages = data.chatMessages.filter((m) => m.session_id !== a.id)
          return null
        }
        case 'list_chat_messages':
          return data.chatMessages
            .filter((m) => m.session_id === a.sessionId)
            .sort((x, y) => x.id - y.id)
            .map((m) => ({ ...m }))
        case 'truncate_chat_messages': {
          data.chatMessages = data.chatMessages.filter(
            (m) => !(m.session_id === a.sessionId && m.id >= a.fromMessageId)
          )
          const s = data.chatSessions.get(a.sessionId)
          if (s) {
            if (!data.chatMessages.some((m) => m.session_id === a.sessionId)) {
              s.title = '新对话'
            }
            s.updated_at = nextTime()
          }
          return null
        }
        case 'add_chat_message': {
          const s = data.chatSessions.get(a.sessionId)
          if (!s) throw new Error('session not found')
          const id = nextId()
          const now = nextTime()
          data.chatMessages.push({
            id,
            session_id: a.sessionId,
            role: a.role,
            content: a.content,
            sources: a.sources || [],
            created_at: now
          })
          if (a.role === 'user' && (!s.title.trim() || s.title === '新对话')) {
            s.title = a.content.trim().slice(0, 30)
          }
          s.updated_at = now
          return id
        }
        case 'list_study_sessions':
          return [...data.studySessions.values()]
            .sort((x, y) => y.updated_at - x.updated_at || y.id - x.id)
            .map((s) => ({ ...s }))
        case 'create_study_session': {
          let root = a.rootNoteId
          if (root != null) {
            if (!active(root)) throw new Error('note not found')
          } else {
            root = nextId()
            const now = nextTime()
            data.notes.set(root, {
              id: root,
              parent_id: null,
              title: a.title,
              content: '',
              updated_at: now,
              board_only: false,
              deleted: false,
              trash_root: null,
              _links: []
            })
          }
          const id = nextId()
          const now = nextTime()
          data.studySessions.set(id, {
            id,
            title: a.title,
            goal: a.goal || '',
            root_note_id: root,
            web_search: !!a.webSearch,
            created_at: now,
            updated_at: now
          })
          return id
        }
        case 'rename_study_session': {
          const s = data.studySessions.get(a.id)
          if (s) {
            s.title = a.title
            s.updated_at = nextTime()
          }
          return null
        }
        case 'delete_study_session': {
          data.studySessions.delete(a.id)
          data.studyMessages = data.studyMessages.filter((m) => m.session_id !== a.id)
          return null
        }
        case 'set_study_root_note': {
          const s = data.studySessions.get(a.id)
          if (!s) throw new Error('session not found')
          if (!active(a.rootNoteId)) throw new Error('note not found')
          s.root_note_id = a.rootNoteId
          s.updated_at = nextTime()
          return null
        }
        case 'list_study_messages':
          return data.studyMessages
            .filter((m) => m.session_id === a.sessionId)
            .sort((x, y) => x.id - y.id)
            .map((m) => ({ ...m }))
        case 'truncate_study_messages': {
          data.studyMessages = data.studyMessages.filter(
            (m) => !(m.session_id === a.sessionId && m.id >= a.fromMessageId)
          )
          const s = data.studySessions.get(a.sessionId)
          if (s) s.updated_at = nextTime()
          return null
        }
        case 'add_study_message': {
          const s = data.studySessions.get(a.sessionId)
          if (!s) throw new Error('session not found')
          const id = nextId()
          const now = nextTime()
          data.studyMessages.push({
            id,
            session_id: a.sessionId,
            role: a.role,
            content: a.content,
            sources: a.sources || [],
            created_at: now
          })
          s.updated_at = now
          return id
        }
        case 'study_notes_context':
          return '笔记上下文'
        case 'web_search':
          return [
            {
              title: '来源',
              url: 'https://example.com',
              snippet: '摘要',
              content: '正文内容'
            }
          ]
        case 'retrieve_notes':
          return [{ id: 1, title: '测试笔记', content: '内容', updated_at: 1 }]
        case 'ai_chat':
          if (a.messages?.[0]?.content?.includes('文件名')) return 'Rust 学习笔记'
          if (a.messages?.[0]?.content?.includes('生成简短标题')) return '测试对话标题'
          return 'AI 回复'
        case 'ai_chat_tools':
          return { content: 'AI 回复', tool_calls: [] }
        default:
          throw new Error(`unexpected command: ${cmd}`)
      }
    }
  }
  return api
}

backend = makeBackend()

const {
  state,
  refreshTree,
  refreshBoards,
  loadBoard,
  openNote,
  closeTab,
  newNote,
  persistNote,
  renameNote,
  removeNote,
  removeNotes,
  createBoardNote,
  removeBoardColumn,
  saveColumnName,
  startColumnRename,
  cancelColumnRename,
  commitColumnRename,
  deleteBoardContents,
  setBatchMode,
  toggleSelected,
  setBoardBatchMode,
  toggleCardSelected,
  setSidebarBoardBatchMode,
  toggleSidebarSelected,
  removeBoardSelection,
  moveNote,
  restoreTrash,
  deleteForever,
  emptyTrash,
  init,
  refreshChatSessions,
  newChatSession,
  selectChatSession,
  sendChatMessage,
  renameChatSession,
  deleteChatSession,
  createStudySession,
  selectStudySession,
  sendStudyMessage,
  deleteStudySession,
  repairStudyNote,
  resolveToolConfirm,
  refreshGraph,
  selectGraphNode,
  recallChatMessage,
  editChatMessage,
  recallStudyMessage,
  editStudyMessage
} = await import('./store.js')
const { dialog } = await import('./dialog.js')
const { setFlusher, clearFlusher } = await import('./lib/saveBridge.js')
const { nextTick } = await import('vue')

function resetStore() {
  Object.assign(state, {
    flat: [],
    tree: [],
    expanded: {},
    currentId: null,
    note: null,
    backlinks: [],
    mode: 'notes',
    view: 'notes',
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
    aiConfig: { base_url: '', model: '', has_key: false },
    chatSessions: [],
    chatCurrentId: null,
    chatMessages: [],
    chatLoading: false,
    studySessions: [],
    studyCurrentId: null,
    studySession: null,
    studyMessages: [],
    studyLoading: false,
    graphNodes: [],
    graphLinks: [],
    graphSelectedId: null,
    graphSearch: '',
    graphShowParents: true,
    graphShowIsolated: true,
    graphAnimate: true,
    graphSettingsOpen: false,
    graphLoading: false,
    graphLoaded: false
  })
}

async function resolveDialog(value) {
  assert.equal(dialog.open, true)
  const resolve = dialog.resolve
  dialog.open = false
  dialog.resolve = null
  resolve?.(value)
  await Promise.resolve()
}

const callsOf = (cmd) => invokeLog.filter((c) => c.cmd === cmd)

test.beforeEach(async () => {
  await nextTick()
  backend.reset()
  resetStore()
  await nextTick()
  lsData.clear()
  invokeLog.length = 0
  dialog.open = false
  dialog.resolve = null
})

test('init: no saved session opens first active note', async () => {
  backend.seedNote('B')
  const a = backend.seedNote('A')
  await init()
  assert.equal(state.currentId, a)
  assert.equal(state.note.title, 'A')
  assert.deepEqual(state.openTabs, [a])
  assert.equal(state.mode, 'notes')
  assert.equal(state.view, 'notes')
})

test('init: restores saved valid session and current tab', async () => {
  const a = backend.seedNote('A')
  const b = backend.seedNote('B')
  lsData.set('notable.session', JSON.stringify({ tabs: [a, b], currentId: b }))
  await init()
  assert.deepEqual(state.openTabs, [a, b])
  assert.equal(state.currentId, b)
  assert.equal(state.note.title, 'B')
})

test('init: saved session falls back to last valid tab when current is missing', async () => {
  const a = backend.seedNote('A')
  const b = backend.seedNote('B')
  lsData.set('notable.session', JSON.stringify({ tabs: [a, 999, b], currentId: 999 }))
  await init()
  assert.deepEqual(state.openTabs, [a, b])
  assert.equal(state.currentId, b)
})

test('init: all saved tabs deleted falls back to first note; empty saved tabs stays empty', async () => {
  const a = backend.seedNote('A')
  lsData.set('notable.session', JSON.stringify({ tabs: [999], currentId: 999 }))
  await init()
  assert.equal(state.currentId, a)
  assert.deepEqual(state.openTabs, [a])

  resetStore()
  backend.reset()
  backend.seedNote('C')
  lsData.set('notable.session', JSON.stringify({ tabs: [], currentId: null }))
  await init()
  assert.equal(state.currentId, null)
  assert.equal(state.note, null)
  assert.deepEqual(state.openTabs, [])
})

test('init: empty database stays empty', async () => {
  await init()
  assert.equal(state.currentId, null)
  assert.equal(state.note, null)
  assert.deepEqual(state.tree, [])
})

test('refreshTree: builds sorted active tree without board-only notes and cleans stale state', async () => {
  const b = backend.seedNote('B')
  const a = backend.seedNote('A')
  const a1 = backend.seedNote('A1', a)
  const hidden = backend.seedNote('隐藏', null, { board_only: true })
  const board = backend.seedBoard('看板')
  const col = backend.seedColumn(board, '列')
  backend.seedCard(col, hidden)
  state.openTabs = [a, 999]
  state.selectedIds = [a1, 999]
  state.currentId = 999
  state.note = { id: 999 }
  await refreshTree()
  assert.deepEqual(
    state.tree.map((n) => n.title),
    ['A', 'B']
  )
  assert.deepEqual(
    state.tree[0].children.map((n) => n.title),
    ['A1']
  )
  assert.ok(!state.tree.some((n) => n.id === hidden))
  assert.ok(state.flat.some((n) => n.id === hidden && n.board_only))
  assert.deepEqual(state.openTabs, [a])
  assert.deepEqual(state.selectedIds, [a1])
  assert.equal(state.currentId, null)
  assert.equal(state.note, null)

  backend.handle('delete_note', { id: a1 })
  state.currentId = a1
  state.note = { id: a1 }
  await refreshTree()
  assert.equal(state.currentId, null)
  assert.equal(state.note, null)
  assert.deepEqual(state.tree[0].children, [])
  assert.equal(state.trash.length, 1)
})

test('openNote: expands ancestors, tracks tabs and backlinks, honors keepView', async () => {
  const root = backend.seedNote('根')
  const mid = backend.seedNote('中', root)
  const leaf = backend.seedNote('叶', mid)
  const src = backend.seedNote('来源', null, { content: `见 [叶](note:${leaf})` })
  await refreshTree()
  state.view = 'search'
  await openNote(leaf)
  assert.equal(state.currentId, leaf)
  assert.equal(state.note.id, leaf)
  assert.equal(state.mode, 'notes')
  assert.equal(state.view, 'notes')
  assert.equal(state.expanded[root], true)
  assert.equal(state.expanded[mid], true)
  assert.deepEqual(state.openTabs, [leaf])
  assert.deepEqual(
    state.backlinks.map((n) => n.id),
    [src]
  )

  const before = callsOf('get_note').length
  state.view = 'search'
  await openNote(leaf, true)
  assert.equal(callsOf('get_note').length, before)
  assert.equal(state.view, 'search')
})

test('openNote: missing note clears matching current and ignores non-matching; pending failure blocks switch', async () => {
  const a = backend.seedNote('A')
  const b = backend.seedNote('B')
  await refreshTree()
  await openNote(a)
  await openNote(999)
  assert.equal(state.currentId, a)
  state.currentId = 999
  state.note = null
  await openNote(999)
  assert.equal(state.currentId, null)
  await openNote(a)
  const flusher = async () => false
  setFlusher(
    flusher,
    () => true,
    () => {}
  )
  await openNote(b)
  assert.equal(state.currentId, a)
  clearFlusher(flusher)
})

test('newNote: creates child, expands parent, opens tab; root uses null parent', async () => {
  const a = backend.seedNote('A')
  await openNote(a)
  const id = await newNote(a)
  assert.equal(state.expanded[a], true)
  assert.equal(state.currentId, id)
  assert.equal(state.note.parent_id, a)
  assert.deepEqual(state.openTabs, [a, id])
  const rootId = await newNote(null)
  assert.equal(state.flat.find((n) => n.id === rootId).parent_id, null)
  assert.equal(state.currentId, rootId)
})

test('persistNote and renameNote: newline normalization, tree and card title sync', async () => {
  const a = backend.seedNote('旧标题')
  const board = backend.seedBoard('板')
  const col = backend.seedColumn(board, '列')
  const card = backend.seedCard(col, a)
  await refreshTree()
  await refreshBoards()
  await openNote(a)
  state.note.title = '新标题'
  const saved = await persistNote({ id: a, title: '新标题', content: '正文' })
  assert.equal(saved, '正文\n')
  assert.equal(state.flat.find((n) => n.id === a).title, '新标题')
  assert.equal(state.tree[0].title, '新标题')
  assert.equal(state.boardDetails[board].cards.find((c) => c.id === card).title, '新标题')
  assert.equal(state.note.title, '新标题')
  const saved2 = await persistNote({ id: a, title: '第三', content: '已换行\n' })
  assert.equal(saved2, '已换行\n')

  await renameNote(a, '第四')
  assert.equal(state.flat.find((n) => n.id === a).title, '第四')
  assert.equal(state.note.title, '第四')
  assert.equal(state.tree[0].title, '第四')
  assert.equal(state.boardDetails[board].cards.find((c) => c.id === card).title, '第四')
})

test('closeTab: inactive close, active neighbor selection, last close, unsaved cancel/discard', async () => {
  const a = backend.seedNote('A')
  const b = backend.seedNote('B')
  const c = backend.seedNote('C')
  await openNote(a)
  await openNote(b)
  await openNote(c)
  await closeTab(a)
  assert.deepEqual(state.openTabs, [b, c])
  assert.equal(state.currentId, c)
  await closeTab(b)
  assert.deepEqual(state.openTabs, [c])
  assert.equal(state.currentId, c)

  const pending = async () => true
  let discarded = 0
  setFlusher(
    pending,
    () => true,
    () => {
      discarded++
    }
  )
  const p1 = closeTab(c)
  await resolveDialog('cancel')
  await p1
  assert.deepEqual(state.openTabs, [c])
  assert.equal(discarded, 0)
  const p2 = closeTab(c)
  await resolveDialog('discard')
  await p2
  assert.equal(discarded, 1)
  assert.deepEqual(state.openTabs, [])
  assert.equal(state.currentId, null)
  assert.equal(state.note, null)
  clearFlusher(pending)

  state.view = 'boards'
  state.mode = 'notes'
  await openNote(a, true)
  await closeTab(a)
  assert.equal(state.mode, 'boards')
})

test('removeNote and removeNotes: recursive trash, top-level dedupe and failure guards', async () => {
  const a = backend.seedNote('A')
  const a1 = backend.seedNote('A1', a)
  const b = backend.seedNote('B')
  await openNote(a)
  const flusher = async () => false
  setFlusher(
    flusher,
    () => true,
    () => {}
  )
  await removeNote(a)
  assert.equal(callsOf('delete_note').length, 0)
  clearFlusher(flusher)

  await removeNote(a)
  assert.equal(state.currentId, null)
  assert.equal(state.note, null)
  assert.deepEqual(
    state.trash.map((t) => t.id),
    [a]
  )
  assert.ok(!state.flat.some((n) => n.id === a || n.id === a1))

  // removing an ancestor of the current note clears current via refreshTree
  const p = backend.seedNote('P')
  const child = backend.seedNote('Child', p)
  await refreshTree()
  await openNote(child)
  await removeNote(p)
  assert.equal(state.currentId, null)

  // batch remove drops selected descendants and deletes only top-level roots
  resetStore()
  backend.reset()
  invokeLog.length = 0
  const r1 = backend.seedNote('R1')
  const r1c = backend.seedNote('R1C', r1)
  const r2 = backend.seedNote('R2')
  await refreshTree()
  const ok = await removeNotes([r1, r1c, r2])
  assert.equal(ok, true)
  assert.deepEqual(
    callsOf('delete_note').map((c) => c.args.id),
    [r1, r2]
  )
  assert.deepEqual(
    state.trash.map((t) => t.id).sort((x, y) => x - y),
    [r1, r2]
  )

  const flusher2 = async () => false
  setFlusher(
    flusher2,
    () => true,
    () => {}
  )
  assert.equal(await removeNotes([r1]), false)
  assert.equal(await removeNotes([]), false)
  clearFlusher(flusher2)
})

test('removeNotes: backend error shows alert and returns false', async () => {
  const a = backend.seedNote('A')
  await refreshTree()
  const originalHandle = backend.handle
  backend.handle = (cmd, args) => {
    if (cmd === 'delete_note') throw new Error('boom')
    return originalHandle(cmd, args)
  }
  try {
    const p = removeNotes([a])
    await new Promise((r) => setTimeout(r, 0))
    assert.equal(dialog.open, true)
    assert.equal(dialog.title, '批量删除失败')
    await resolveDialog(true)
    assert.equal(await p, false)
  } finally {
    backend.handle = originalHandle
  }
})

test('refreshBoards: details, board note ids, stale selection cleanup and empty state', async () => {
  const b1 = backend.seedBoard('一号')
  const b2 = backend.seedBoard('二号')
  const c1 = backend.seedColumn(b1, '列一')
  const c2 = backend.seedColumn(b2, '列二')
  const n1 = backend.seedNote('N1')
  const n2 = backend.seedNote('N2')
  const card1 = backend.seedCard(c1, n1)
  const card2 = backend.seedCard(c2, n2)
  state.selectedSidebarBoardIds = [b1, 999]
  state.selectedSidebarColumnIds = [c1, 999]
  state.selectedSidebarCardIds = [card2, 999]
  await refreshBoards()
  assert.deepEqual(
    state.boards.map((b) => b.id),
    [b1, b2]
  )
  assert.equal(state.boardId, b1)
  assert.deepEqual(
    state.boardDetails[b1].columns.map((c) => c.id),
    [c1]
  )
  assert.deepEqual(
    state.boardDetails[b2].cards.map((c) => c.id),
    [card2]
  )
  assert.deepEqual(
    state.boardNoteIds.sort((x, y) => x - y),
    [n1, n2]
  )
  assert.deepEqual(state.selectedSidebarBoardIds, [b1])
  assert.deepEqual(state.selectedSidebarColumnIds, [c1])
  assert.deepEqual(state.selectedSidebarCardIds, [card2])

  backend.data.boards.clear()
  backend.data.columns.clear()
  backend.data.cards.clear()
  await refreshBoards()
  assert.deepEqual(state.boards, [])
  assert.equal(state.boardId, null)
  assert.equal(state.boardData, null)
  assert.deepEqual(state.boardDetails, {})
})

test('loadBoard: loads board data, filters selected cards, resets batch on board switch, ignores stale response', async () => {
  const b1 = backend.seedBoard('B1')
  const b2 = backend.seedBoard('B2')
  const c1 = backend.seedColumn(b1, 'C1')
  const c2 = backend.seedColumn(b2, 'C2')
  const n1 = backend.seedNote('N1')
  const n2 = backend.seedNote('N2')
  const card1 = backend.seedCard(c1, n1)
  const card2 = backend.seedCard(c2, n2)
  state.boardId = b1
  state.boardBatchMode = true
  state.selectedCardIds = [card1, 999]
  await loadBoard(b1)
  assert.equal(state.boardData.columns[0].id, c1)
  assert.equal(state.boardBatchMode, true)
  assert.deepEqual(state.selectedCardIds, [card1])

  await loadBoard(b2)
  assert.equal(state.boardBatchMode, false)
  assert.deepEqual(state.selectedCardIds, [])
  assert.equal(state.boardData.columns[0].id, c2)

  // stale response from b1 completing after b2 must not overwrite state
  state.boardDetails = {}
  let release
  const originalHandle = backend.handle
  backend.handle = (cmd, args) => {
    if (cmd === 'board_data' && args.boardId === b1) {
      return new Promise((resolve) => {
        release = () => resolve(originalHandle(cmd, args))
      })
    }
    return originalHandle(cmd, args)
  }
  try {
    const pOld = loadBoard(b1)
    await Promise.resolve()
    state.boardData = null
    await loadBoard(b2)
    release()
    await pOld
    assert.equal(state.boardId, b2)
    assert.equal(state.boardData.columns[0].id, c2)
    assert.equal(state.boardDetails[b1], undefined)
  } finally {
    backend.handle = originalHandle
  }
})

test('board note and column operations: create board note, rename/delete column, board contents', async () => {
  const board = backend.seedBoard('B')
  const col1 = backend.seedColumn(board, 'C1')
  const col2 = backend.seedColumn(board, 'C2')
  const note = backend.seedNote('普通')
  backend.seedCard(col1, note)
  await refreshBoards()
  state.boardId = board
  await loadBoard(board)

  const boardNoteId = await createBoardNote(col1)
  assert.equal(state.currentId, boardNoteId)
  assert.equal(state.note.title, '新任务')
  assert.ok(state.flat.find((n) => n.id === boardNoteId).board_only)
  assert.ok(state.boardNoteIds.includes(boardNoteId))
  assert.equal(state.boardData.columns.length, 2)

  startColumnRename({ id: col2, name: 'C2' }, 'sidebar')
  assert.equal(state.renamingColumnId, col2)
  assert.equal(state.renameColumnDraft, 'C2')
  cancelColumnRename()
  assert.equal(state.renamingColumnId, null)
  startColumnRename({ id: col2, name: 'C2' }, 'main')
  state.renameColumnDraft = '  新列  '
  await commitColumnRename({ id: col2, name: 'C2' })
  assert.equal(state.renamingColumnId, null)
  assert.equal(backend.data.columns.get(col2).name, '新列')
  await saveColumnName({ id: col2, name: '新列' }, '新列')
  const renameCalls = callsOf('rename_column').length
  await saveColumnName({ id: col2, name: '新列' }, '   ')
  assert.equal(callsOf('rename_column').length, renameCalls)

  // cancel delete column
  const pCancel = removeBoardColumn(col2)
  await resolveDialog(false)
  await pCancel
  assert.ok(backend.data.columns.has(col2))

  // confirm delete column moves its notes to trash and removes cards
  const pDelete = removeBoardColumn(col1)
  await resolveDialog(true)
  await pDelete
  assert.ok(!backend.data.columns.has(col1))
  assert.ok(!state.flat.some((n) => n.id === note || n.id === boardNoteId))
  assert.deepEqual(
    state.trash.map((t) => t.id).sort((x, y) => x - y),
    [note, boardNoteId].sort((x, y) => x - y)
  )

  // board contents deletion
  const board2 = backend.seedBoard('B2')
  const col3 = backend.seedColumn(board2, 'C3')
  const n3 = backend.seedNote('N3')
  backend.seedCard(col3, n3)
  await refreshBoards()
  const ok = await deleteBoardContents(board2)
  assert.equal(ok, true)
  assert.ok(!backend.data.boards.has(board2))
  await refreshTree()
  assert.ok(state.flat.every((n) => n.id !== n3))
  resetStore()
  backend.reset()
  await refreshBoards()
  const emptyBoard = backend.seedBoard('Empty')
  const okEmpty = await deleteBoardContents(emptyBoard)
  assert.equal(okEmpty, true)
})

test('batch selection state: toggles and mutual exclusion', () => {
  setBatchMode(true)
  toggleSelected(1)
  toggleSelected(2)
  toggleSelected(1)
  assert.deepEqual(state.selectedIds, [2])
  setBatchMode(false)
  assert.deepEqual(state.selectedIds, [])

  setSidebarBoardBatchMode(true)
  toggleSidebarSelected('board', 1)
  toggleSidebarSelected('column', 2)
  toggleSidebarSelected('card', 3)
  toggleSidebarSelected('board', 1)
  assert.deepEqual(state.selectedSidebarBoardIds, [])
  assert.deepEqual(state.selectedSidebarColumnIds, [2])
  assert.deepEqual(state.selectedSidebarCardIds, [3])
  setBoardBatchMode(true)
  assert.equal(state.sidebarBoardBatchMode, false)
  assert.deepEqual(state.selectedSidebarColumnIds, [])
  assert.deepEqual(state.selectedSidebarCardIds, [])
  toggleCardSelected(10)
  toggleCardSelected(11)
  toggleCardSelected(10)
  assert.deepEqual(state.selectedCardIds, [11])
  setBoardBatchMode(false)
  assert.deepEqual(state.selectedCardIds, [])

  setBoardBatchMode(true)
  toggleCardSelected(20)
  setSidebarBoardBatchMode(true)
  assert.equal(state.boardBatchMode, false)
  assert.deepEqual(state.selectedCardIds, [])
  setSidebarBoardBatchMode(false)
  assert.deepEqual(state.selectedSidebarBoardIds, [])
})

test('removeBoardSelection: top-level containers delete notes, cards only remove cards, stale entries ignored', async () => {
  const b1 = backend.seedBoard('B1')
  const b2 = backend.seedBoard('B2')
  const colA = backend.seedColumn(b1, 'A')
  const colB = backend.seedColumn(b1, 'B')
  const colC = backend.seedColumn(b2, 'C')
  const colD = backend.seedColumn(b2, 'D')
  const n1 = backend.seedNote('N1')
  const n2 = backend.seedNote('N2')
  const n3 = backend.seedNote('N3')
  const n4 = backend.seedNote('N4')
  const c1 = backend.seedCard(colA, n1)
  const c2 = backend.seedCard(colB, n2)
  const c3 = backend.seedCard(colC, n3)
  const c4 = backend.seedCard(colD, n4)
  await refreshBoards()
  state.boardId = b2
  await loadBoard(b2)
  const ok = await removeBoardSelection([b1, 999], [colC, colB], [c2, c4, 999])
  assert.equal(ok, true)
  assert.ok(!backend.data.boards.has(b1))
  assert.ok(backend.data.boards.has(b2))
  assert.ok(!backend.data.columns.has(colC))
  assert.ok(backend.data.columns.has(colD))
  assert.ok(!backend.data.cards.has(c1))
  assert.ok(!backend.data.cards.has(c2))
  assert.ok(!backend.data.cards.has(c3))
  assert.ok(!backend.data.cards.has(c4))
  for (const id of [n1, n2, n3]) assert.ok(state.trash.some((t) => t.id === id))
  assert.ok(
    state.flat.some((n) => n.id === n4),
    'card-only removal must keep its note'
  )
  assert.equal(state.boardId, b2)
})

test('refreshGraph loads active nodes and links and clears stale selection', async () => {
  const a = backend.seedNote('A', null, { content: '见 [B](note:2)' })
  const b = backend.seedNote('B')
  await refreshGraph()
  assert.equal(state.graphNodes.length, 2)
  assert.equal(state.graphLinks.length, 1)
  assert.equal(state.graphLinks[0].source, a)
  assert.equal(state.graphLinks[0].target, b)
  selectGraphNode(999)
  await refreshGraph()
  assert.equal(state.graphSelectedId, null)
})

test('trash helpers, moveNote and alert paths', async () => {
  const a = backend.seedNote('A')
  const b = backend.seedNote('B')
  await refreshTree()
  await moveNote(a, b)
  assert.equal(state.flat.find((n) => n.id === a).parent_id, b)
  assert.equal(state.expanded[b], true)
  const originalHandle = backend.handle
  backend.handle = (cmd, args) => {
    if (cmd === 'move_note') throw new Error('bad move')
    return originalHandle(cmd, args)
  }
  try {
    const p = moveNote(b, a)
    await new Promise((r) => setTimeout(r, 0))
    assert.equal(dialog.open, true)
    assert.equal(dialog.title, '无法移动')
    await resolveDialog(true)
    await p
  } finally {
    backend.handle = originalHandle
  }

  await deleteNoteHelper(a)
  assert.ok(!state.flat.some((n) => n.id === a))
  await restoreTrash(a)
  assert.ok(state.flat.some((n) => n.id === a))
  await deleteNoteHelper(a)
  await deleteForever(a)
  assert.ok(!state.trash.some((t) => t.id === a))
  await deleteNoteHelper(b)
  await emptyTrash()
  assert.deepEqual(state.trash, [])
})

test('removeNote flushes pending changes even when deleting an ancestor', async () => {
  const parent = backend.seedNote('P')
  const child = backend.seedNote('Child', parent)
  await refreshTree()
  await openNote(child)
  let flushes = 0
  const blocked = async () => {
    flushes++
    return false
  }
  setFlusher(
    blocked,
    () => true,
    () => {}
  )
  await removeNote(parent)
  assert.equal(flushes, 1)
  assert.equal(callsOf('delete_note').length, 0)
  assert.equal(state.currentId, child)
  clearFlusher(blocked)

  const allowed = async () => {
    flushes++
    return true
  }
  setFlusher(
    allowed,
    () => true,
    () => {}
  )
  await removeNote(parent)
  assert.equal(flushes, 2)
  assert.equal(state.currentId, null)
  assert.ok(state.trash.some((t) => t.id === parent))
  clearFlusher(allowed)
})

test('refreshTree returns to board view when current note disappears', async () => {
  const n = backend.seedNote('N')
  await refreshTree()
  await openNote(n)
  state.view = 'boards'
  state.mode = 'notes'
  backend.handle('delete_note', { id: n })
  await refreshTree()
  assert.equal(state.currentId, null)
  assert.equal(state.mode, 'boards')
})

test('loadBoard failure restores previous board and alerts', async () => {
  const b1 = backend.seedBoard('B1')
  const b2 = backend.seedBoard('B2')
  const c1 = backend.seedColumn(b1, 'C1')
  backend.seedColumn(b2, 'C2')
  await refreshBoards()
  state.boardId = b1
  await loadBoard(b1)
  assert.equal(state.boardData.columns[0].id, c1)
  const originalHandle = backend.handle
  backend.handle = (cmd, args) => {
    if (cmd === 'board_data' && args.boardId === b2) throw new Error('boom')
    return originalHandle(cmd, args)
  }
  try {
    const p = loadBoard(b2)
    await new Promise((r) => setTimeout(r, 0))
    assert.equal(dialog.open, true)
    assert.equal(dialog.title, '加载看板失败')
    await resolveDialog(true)
    assert.equal(await p, false)
    assert.equal(state.boardId, b1)
    assert.equal(state.boardData.columns[0].id, c1)
  } finally {
    backend.handle = originalHandle
  }
})

test('refreshBoards failure keeps previous details and alerts', async () => {
  const b = backend.seedBoard('B')
  backend.seedColumn(b, 'C')
  await refreshBoards()
  assert.ok(state.boardDetails[b])
  const originalHandle = backend.handle
  backend.handle = (cmd, args) => {
    if (cmd === 'list_boards') throw new Error('boom')
    return originalHandle(cmd, args)
  }
  try {
    const p = refreshBoards()
    await new Promise((r) => setTimeout(r, 0))
    assert.equal(dialog.open, true)
    assert.equal(dialog.title, '加载看板失败')
    await resolveDialog(true)
    assert.equal(await p, false)
    assert.equal(state.boardId, b)
    assert.ok(state.boardDetails[b])
  } finally {
    backend.handle = originalHandle
  }
})

test('chat sessions: create, send persists messages, rename and delete', async () => {
  const id = await newChatSession()
  assert.ok(id)
  await sendChatMessage('你好')
  assert.equal(state.chatLoading, false)
  assert.equal(state.chatMessages.length, 2)
  assert.equal(state.chatMessages[1].role, 'assistant')
  assert.equal(state.chatMessages[1].content, 'AI 回复')
  assert.equal(state.chatMessages[1].sources[0].title, '测试笔记')
  await new Promise((r) => setTimeout(r, 0))
  assert.equal(state.chatSessions.find((s) => s.id === id).title, '测试对话标题')
  assert.equal(backend.data.chatMessages.length, 2)

  await renameChatSession(id, '新名字')
  assert.equal(state.chatSessions.find((s) => s.id === id).title, '新名字')

  const id2 = await newChatSession()
  await selectChatSession(id)
  assert.equal(state.chatMessages.length, 2)
  await deleteChatSession(id)
  assert.equal(state.chatCurrentId, id2)
  assert.ok(!backend.data.chatSessions.has(id))
})

test('chat send auto-creates a session when none is selected', async () => {
  assert.equal(state.chatCurrentId, null)
  await sendChatMessage('自动新建对话')
  await new Promise((r) => setTimeout(r, 0))
  assert.ok(state.chatCurrentId)
  assert.equal(state.chatSessions.length, 1)
  assert.equal(state.chatSessions[0].title, '测试对话标题')
  assert.equal(state.chatMessages.length, 2)
  assert.equal(backend.data.chatSessions.size, 1)
})

test('AI assistant tool call writes note only after user confirms', async () => {
  let rounds = 0
  const originalHandle = backend.handle
  backend.handle = (cmd, args) => {
    if (cmd === 'ai_chat_tools') {
      rounds++
      if (rounds === 1) {
        return {
          content: '',
          tool_calls: [
            {
              id: 'call_1',
              name: 'create_note',
              arguments: JSON.stringify({ title: 'AI 写的笔记', content: '正文内容' })
            }
          ]
        }
      }
      return { content: '已写入笔记《AI 写的笔记》。', tool_calls: [] }
    }
    return originalHandle(cmd, args)
  }
  try {
    const p = sendChatMessage('帮我写一篇笔记')
    await new Promise((r) => setTimeout(r, 0))
    assert.equal(dialog.open, false)
    const confirm = state.chatMessages.find((m) => m.role === 'confirm')
    assert.ok(confirm)
    assert.equal(confirm.pending, true)
    assert.equal(confirm.title, '新建笔记')
    assert.ok(confirm.message.includes('AI 写的笔记'))
    resolveToolConfirm(confirm.id, true)
    await p
    assert.equal(confirm.status, 'done')
    assert.ok(
      [...backend.data.notes.values()].some(
        (n) => n.title === 'AI 写的笔记' && n.content === '正文内容'
      )
    )
    assert.equal(state.chatMessages.at(-1).content, '已写入笔记《AI 写的笔记》。')
    assert.ok(state.chatMessages.at(-1).sources.some((s) => s.title === 'AI 写的笔记'))
  } finally {
    backend.handle = originalHandle
  }
})

test('recall and edit chat messages truncate and regenerate', async () => {
  await sendChatMessage('第一问')
  await new Promise((r) => setTimeout(r, 0))
  assert.equal(state.chatMessages.length, 2)
  const firstUserId = state.chatMessages[0].id
  assert.equal(await recallChatMessage(firstUserId), true)
  assert.equal(state.chatMessages.length, 0)
  assert.equal(backend.data.chatMessages.length, 0)
  assert.equal(state.chatSessions[0].title, '新对话')

  await sendChatMessage('第二问')
  await new Promise((r) => setTimeout(r, 0))
  assert.equal(state.chatMessages.length, 2)
  const secondUserId = state.chatMessages[0].id
  await editChatMessage(secondUserId, '修改后的问题')
  assert.equal(state.chatMessages.length, 2)
  assert.equal(state.chatMessages[0].content, '修改后的问题')
  assert.equal(backend.data.chatMessages.length, 2)
  assert.ok(state.chatMessages[1].content)
})

test('recall and edit study messages truncate and regenerate', async () => {
  const id = await createStudySession({
    title: '主题',
    goal: '',
    rootNoteId: null,
    webSearch: true
  })
  await new Promise((r) => setTimeout(r, 0))
  assert.equal(state.studyMessages.length, 1)
  await sendStudyMessage('第一问')
  const firstUserId = state.studyMessages[1].id
  assert.equal(state.studyMessages.length, 3)
  assert.equal(await recallStudyMessage(firstUserId), true)
  assert.equal(state.studyMessages.length, 1)
  assert.equal(backend.data.studyMessages.length, 1)

  await sendStudyMessage('第二问')
  const secondUserId = state.studyMessages[1].id
  await editStudyMessage(secondUserId, '修改后的问题')
  assert.equal(state.studyMessages.length, 3)
  assert.equal(state.studyMessages[1].content, '修改后的问题')
  assert.ok(state.studySession.id === id)
})

test('selecting an unnamed chat session generates a title', async () => {
  const id = 900
  backend.data.chatSessions.set(id, {
    id,
    title: '新对话',
    created_at: 1,
    updated_at: 1
  })
  backend.data.chatMessages.push({
    id: id + 100,
    session_id: id,
    role: 'user',
    content: '帮我解释一下 Rust 所有权',
    sources: [],
    created_at: 1
  })
  await refreshChatSessions()
  await selectChatSession(id)
  await new Promise((r) => setTimeout(r, 0))
  assert.equal(state.chatSessions.find((s) => s.id === id).title, '测试对话标题')
})

test('writing request without tool call is nudged to save note', async () => {
  let rounds = 0
  const originalHandle = backend.handle
  backend.handle = (cmd, args) => {
    if (cmd === 'ai_chat_tools') {
      rounds++
      if (rounds === 1) return { content: '这是我的文章草稿。', tool_calls: [] }
      if (rounds === 2) {
        return {
          content: '',
          tool_calls: [
            {
              id: 'call_save',
              name: 'create_note',
              arguments: JSON.stringify({ title: '鲁迅风格纪念文章', content: '文章正文' })
            }
          ]
        }
      }
      return { content: '已保存到笔记《鲁迅风格纪念文章》。', tool_calls: [] }
    }
    return originalHandle(cmd, args)
  }
  try {
    const p = sendChatMessage('帮我写一篇纪念鲁迅先生的文章')
    await new Promise((r) => setTimeout(r, 0))
    const confirm = state.chatMessages.find((m) => m.role === 'confirm')
    assert.ok(confirm)
    assert.equal(confirm.title, '新建笔记')
    resolveToolConfirm(confirm.id, true)
    await p
    assert.equal(rounds, 3)
    assert.ok([...backend.data.notes.values()].some((n) => n.title === '鲁迅风格纪念文章'))
    assert.equal(state.chatMessages.at(-1).content, '已保存到笔记《鲁迅风格纪念文章》。')
    assert.ok(state.chatMessages.at(-1).sources.some((s) => s.title === '鲁迅风格纪念文章'))
  } finally {
    backend.handle = originalHandle
  }
})

test('AI board tools create board and soft-delete card notes when deleting board', async () => {
  const board = backend.seedBoard('旧看板')
  const col = backend.seedColumn(board, '待办')
  const note = backend.seedNote('卡片的笔记')
  backend.seedCard(col, note)
  await refreshBoards()
  await refreshTree()
  const originalHandle = backend.handle
  const replies = [
    {
      content: '',
      tool_calls: [
        { id: 'cb', name: 'create_board', arguments: JSON.stringify({ name: '新看板' }) }
      ]
    },
    { content: '已创建新看板', tool_calls: [] },
    {
      content: '',
      tool_calls: [
        { id: 'db', name: 'delete_board', arguments: JSON.stringify({ board_id: board }) }
      ]
    },
    { content: '已删除旧看板', tool_calls: [] }
  ]
  backend.handle = (cmd, args) => {
    if (cmd === 'ai_chat_tools') return replies.shift() || { content: 'AI 回复', tool_calls: [] }
    return originalHandle(cmd, args)
  }
  try {
    const p1 = sendChatMessage('新建看板')
    await new Promise((r) => setTimeout(r, 0))
    const c1 = [...state.chatMessages].reverse().find((m) => m.role === 'confirm' && m.pending)
    assert.ok(c1)
    assert.equal(c1.title, '新建看板')
    resolveToolConfirm(c1.id, true)
    await p1
    assert.ok([...backend.data.boards.values()].some((b) => b.name === '新看板'))

    const p2 = sendChatMessage('删除旧看板')
    await new Promise((r) => setTimeout(r, 0))
    const c2 = [...state.chatMessages].reverse().find((m) => m.role === 'confirm' && m.pending)
    assert.ok(c2)
    assert.equal(c2.title, '删除看板')
    assert.ok(c2.message.includes('卡片的笔记'))
    resolveToolConfirm(c2.id, true)
    await p2
    assert.ok(!backend.data.boards.has(board))
    assert.equal(backend.data.notes.get(note).deleted, true)
    assert.ok(state.trash.some((t) => t.id === note))
  } finally {
    backend.handle = originalHandle
  }
})

test('tool confirm cards are excluded from model history', async () => {
  await newChatSession()
  state.chatMessages = [
    { id: 1, role: 'user', content: '之前的问题', sources: [] },
    {
      id: 'confirm-1',
      role: 'confirm',
      pending: false,
      status: 'done',
      title: '新建笔记',
      message: '预览'
    },
    { id: 2, role: 'assistant', content: '之前的回答', sources: [] }
  ]
  let seenRoles = []
  const originalHandle = backend.handle
  backend.handle = (cmd, args) => {
    if (cmd === 'ai_chat_tools') {
      seenRoles = args.messages.map((m) => m.role)
      return { content: 'AI 回复', tool_calls: [] }
    }
    return originalHandle(cmd, args)
  }
  try {
    await sendChatMessage('继续')
    assert.ok(seenRoles.length > 0)
    assert.ok(!seenRoles.includes('confirm'))
    assert.deepEqual([...new Set(seenRoles)].sort(), ['assistant', 'system', 'user'])
  } finally {
    backend.handle = originalHandle
  }
})

test('study sessions: create opens linked note, persists turns, delete keeps note', async () => {
  const id = await createStudySession({
    title: 'Rust 所有权',
    goal: '能解释借用',
    rootNoteId: null,
    webSearch: false
  })
  assert.ok(id)
  await new Promise((r) => setTimeout(r, 0))
  assert.equal(state.studyCurrentId, id)
  assert.equal(state.studySession.title, 'Rust 所有权')
  assert.equal(state.studySession.web_search, true)
  assert.equal(state.studyMessages.length, 1)
  assert.equal(state.studyMessages[0].role, 'assistant')
  assert.equal(state.studyMessages[0].content, 'AI 回复')
  assert.equal(state.studyMessages[0].sources[0].url, 'https://example.com')
  const root = state.studySession.root_note_id
  assert.equal(state.currentId, root)
  assert.equal(state.note.title, 'Rust 学习笔记')

  backend.data.studySessions.get(id).web_search = false
  const beforeSearch = callsOf('web_search').length
  await sendStudyMessage('继续')
  assert.equal(state.studyLoading, false)
  assert.equal(callsOf('web_search').length, beforeSearch + 1)
  assert.equal(state.studyMessages.length, 3)
  assert.equal(state.studyMessages[2].sources[0].url, 'https://example.com')

  const noteCount = backend.data.notes.size
  await deleteStudySession(id)
  assert.equal(state.studyCurrentId, null)
  assert.ok(backend.data.notes.has(root))
  assert.equal(backend.data.notes.size, noteCount)
})

test('repairStudyNote creates and links a new note when root is missing', async () => {
  const id = await createStudySession({
    title: '丢失笔记',
    goal: '',
    rootNoteId: null,
    webSearch: false
  })
  await new Promise((r) => setTimeout(r, 0))
  const oldRoot = state.studySession.root_note_id
  backend.handle('delete_note', { id: oldRoot })
  await refreshTree()
  await selectStudySession(id)
  assert.equal(state.note, null)
  const ok = await repairStudyNote(id)
  assert.equal(ok, true)
  assert.ok(state.note)
  assert.notEqual(state.note.id, oldRoot)
  assert.equal(state.studySession.root_note_id, state.note.id)
})

async function deleteNoteHelper(id) {
  backend.handle('delete_note', { id })
  await refreshTree()
}
