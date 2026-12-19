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
  const visibilityOf = (n) => n.ai_visibility || 'inherit'
  const effectiveVisible = (n) => {
    const chain = []
    const seen = new Set()
    let cur = n
    while (cur && !seen.has(cur.id)) {
      seen.add(cur.id)
      chain.unshift(cur)
      cur = cur.parent_id != null ? data.notes.get(cur.parent_id) : null
    }
    let inheritedHidden = false
    let visible = true
    for (const item of chain) {
      const vis = visibilityOf(item)
      if (vis === 'allow') visible = true
      else if (vis === 'deny' || vis === 'private') visible = false
      else visible = !inheritedHidden
      inheritedHidden = inheritedHidden || vis === 'private'
    }
    return visible
  }
  const effectiveHidden = (n) => !effectiveVisible(n)
  const meta = (n) => ({
    id: n.id,
    parent_id: n.parent_id,
    title: n.title,
    updated_at: n.updated_at,
    board_only: !!n.board_only,
    ai_visibility: visibilityOf(n),
    ai_visible: effectiveVisible(n),
    external_path: n.external_path || null
  })
  const noteOut = (n) => ({
    id: n.id,
    parent_id: n.parent_id,
    title: n.title,
    content: n.content,
    updated_at: n.updated_at,
    ai_visibility: visibilityOf(n),
    ai_visible: effectiveVisible(n),
    external_path: n.external_path || null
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
        ai_visibility: opts.ai_visibility || 'inherit',
        external_path: opts.external_path || null,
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
        case 'list_tree_for_ai':
          return [...data.notes.values()]
            .filter((n) => !n.deleted && !n.external_path && !effectiveHidden(n))
            .sort((x, y) => y.updated_at - x.updated_at)
            .map(meta)
        case 'get_note': {
          const n = active(a.id)
          return n ? noteOut(n) : null
        }
        case 'get_note_for_ai': {
          const n = active(a.id)
          return n && !n.external_path && !effectiveHidden(n) ? noteOut(n) : null
        }
        case 'take_cli_open_file':
          return data.cliOpenFile || null
        case 'open_external_md': {
          let n = [...data.notes.values()].find(
            (x) => x.external_path === a.path && !x.deleted
          )
          if (!n) {
            const id = nextId()
            n = {
              id,
              parent_id: null,
              title: String(a.path).split(/[\\/]/).pop().replace(/\.md$/i, ''),
              content: data.externalContent || '',
              updated_at: nextTime(),
              board_only: false,
              ai_visibility: 'inherit',
              external_path: a.path,
              deleted: false,
              trash_root: null,
              _links: []
            }
            data.notes.set(id, n)
          }
          return noteOut(n)
        }
        case 'set_note_ai_visibility': {
          const n = active(a.id)
          if (!n) throw new Error('note not found')
          n.ai_visibility = a.visibility || 'inherit'
          n.updated_at = nextTime()
          return null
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
            ai_visibility: 'inherit',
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
            ai_visibility: 'inherit',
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
        case 'backlinks_for_ai':
          return [...data.notes.values()]
            .filter(
              (n) =>
                !n.deleted &&
                !effectiveHidden(n) &&
                !effectiveHidden(active(a.id) || {}) &&
                (n._links || []).includes(a.id)
            )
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
        case 'board_data':
        case 'board_data_for_ai': {
          const columns = sortedColumns(a.boardId).map((c) => ({ ...c }))
          const colIds = new Set(columns.map((c) => c.id))
          const cards = [...data.cards.values()]
            .filter(
              (c) =>
                colIds.has(c.column_id) &&
                active(c.note_id) &&
                (cmd !== 'board_data_for_ai' || !effectiveHidden(active(c.note_id)))
            )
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
        case 'study_notes_context': {
          const root = active(a.rootNoteId)
          const rootHidden = !!root && effectiveHidden(root)
          return {
            content: rootHidden ? '' : '笔记上下文',
            hidden_excluded: 0,
            root_hidden: rootHidden
          }
        }
        case 'search_notes':
        case 'search_notes_for_ai': {
          const q = (a.q || '').toLowerCase()
          return [...data.notes.values()]
            .filter(
              (n) =>
                !n.deleted &&
                (cmd !== 'search_notes_for_ai' || !effectiveHidden(n)) &&
                ((n.title || '').toLowerCase().includes(q) ||
                  (n.content || '').toLowerCase().includes(q))
            )
            .map((n) => ({
              id: n.id,
              title: n.title,
              snippet: (n.content || '').slice(0, 50),
              updated_at: n.updated_at
            }))
        }
        case 'image_search':
          return [
            {
              url: 'https://img.example.com/a.jpg',
              thumbnail: 'https://img.example.com/t.jpg',
              title: '示例图片'
            }
          ]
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
        case 'retrieve_notes_for_ai':
          return [{ id: 1, title: '测试笔记', content: '内容', updated_at: 1 }]
        case 'claim_mcp_write':
          return true
        case 'resolve_mcp_write':
          return null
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
  editStudyMessage,
  openStudyNote,
  newStudyNote,
  refreshStudySessions,
  renameStudySession,
  startStudy,
  handleMcpWriteRequest,
  openExternalFile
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
    autoSave: false,
    autoSaveDelay: 1000,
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

test('refreshTree and openNote alert on backend failures; backlinks errors are ignored', async () => {
  const a = backend.seedNote('A')
  const originalHandle = backend.handle

  backend.handle = (cmd, args) => {
    if (cmd === 'list_tree') throw new Error('tree boom')
    return originalHandle(cmd, args)
  }
  try {
    const p = refreshTree()
    await new Promise((r) => setTimeout(r, 0))
    assert.equal(dialog.title, '加载笔记失败')
    await resolveDialog(true)
    assert.equal(await p, false)
  } finally {
    backend.handle = originalHandle
  }

  backend.handle = (cmd, args) => {
    if (cmd === 'list_trash') throw new Error('trash boom')
    return originalHandle(cmd, args)
  }
  try {
    const p = refreshTree()
    await new Promise((r) => setTimeout(r, 0))
    assert.equal(dialog.title, '加载笔记失败')
    await resolveDialog(true)
    assert.equal(await p, false)
  } finally {
    backend.handle = originalHandle
  }

  backend.handle = (cmd, args) => {
    if (cmd === 'get_note') throw new Error('get boom')
    return originalHandle(cmd, args)
  }
  try {
    const p = openNote(a)
    await new Promise((r) => setTimeout(r, 0))
    assert.equal(dialog.title, '打开笔记失败')
    await resolveDialog(true)
    await p
    assert.equal(state.currentId, null)
  } finally {
    backend.handle = originalHandle
  }

  backend.handle = (cmd, args) => {
    if (cmd === 'backlinks') throw new Error('links boom')
    return originalHandle(cmd, args)
  }
  try {
    await openNote(a)
    assert.equal(state.currentId, a)
    assert.deepEqual(state.backlinks, [])
  } finally {
    backend.handle = originalHandle
  }
})

test('store helpers alert on create/rename/delete/cleanup failures', async () => {
  await refreshTree()
  const a = backend.seedNote('A')
  await refreshTree()
  const board = backend.seedBoard('B')
  const col = backend.seedColumn(board, 'C')
  await refreshBoards()
  const originalHandle = backend.handle

  backend.handle = (cmd, args) => {
    if (cmd === 'create_note') throw new Error('create boom')
    return originalHandle(cmd, args)
  }
  try {
    const p = newNote(null)
    await new Promise((r) => setTimeout(r, 0))
    assert.equal(dialog.title, '新建笔记失败')
    await resolveDialog(true)
    assert.equal(await p, null)
  } finally {
    backend.handle = originalHandle
  }

  backend.handle = (cmd, args) => {
    if (cmd === 'rename_note') throw new Error('rename boom')
    return originalHandle(cmd, args)
  }
  try {
    const p = renameNote(a, '新名')
    await new Promise((r) => setTimeout(r, 0))
    assert.equal(dialog.title, '重命名失败')
    await resolveDialog(true)
    assert.equal(await p, false)
  } finally {
    backend.handle = originalHandle
  }

  backend.handle = (cmd, args) => {
    if (cmd === 'delete_note') throw new Error('delete boom')
    return originalHandle(cmd, args)
  }
  try {
    const p = removeNote(a)
    await new Promise((r) => setTimeout(r, 0))
    assert.equal(dialog.title, '删除失败')
    await resolveDialog(true)
    assert.equal(await p, false)
  } finally {
    backend.handle = originalHandle
  }

  backend.handle = (cmd, args) => {
    if (cmd === 'create_board_note') throw new Error('board note boom')
    return originalHandle(cmd, args)
  }
  try {
    const p = createBoardNote(col)
    await new Promise((r) => setTimeout(r, 0))
    assert.equal(dialog.title, '新建笔记失败')
    await resolveDialog(true)
    assert.equal(await p, null)
  } finally {
    backend.handle = originalHandle
  }

  for (const [cmd, fn, title] of [
    ['restore_note', () => restoreTrash(a), '还原失败'],
    ['delete_forever', () => deleteForever(a), '永久删除失败'],
    ['empty_trash', () => emptyTrash(), '清空回收站失败']
  ]) {
    backend.handle = (c, args) => {
      if (c === cmd) throw new Error('cleanup boom')
      return originalHandle(c, args)
    }
    try {
      const p = fn()
      await new Promise((r) => setTimeout(r, 0))
      assert.equal(dialog.title, title)
      await resolveDialog(true)
      assert.equal(await p, false)
    } finally {
      backend.handle = originalHandle
    }
  }
})

test('column rename/delete and board deletion error, cancel and pending guards', async () => {
  const board = backend.seedBoard('B')
  const col1 = backend.seedColumn(board, 'C1')
  const col2 = backend.seedColumn(board, 'C2')
  const note = backend.seedNote('N')
  backend.seedCard(col1, note)
  await refreshBoards()
  await refreshTree()
  const originalHandle = backend.handle

  await commitColumnRename({ id: 999, name: 'X' })
  startColumnRename({ id: col2, name: 'C2' }, 'main')
  state.renamingColumnId = 999
  await commitColumnRename({ id: col2, name: 'C2' })
  assert.equal(callsOf('rename_column').length, 0)
  cancelColumnRename()

  backend.handle = (cmd, args) => {
    if (cmd === 'rename_column') throw new Error('rename column boom')
    return originalHandle(cmd, args)
  }
  try {
    const p = saveColumnName({ id: col2, name: 'C2' }, '新列')
    await new Promise((r) => setTimeout(r, 0))
    assert.equal(dialog.title, '重命名列失败')
    await resolveDialog(true)
    assert.equal(await p, false)
  } finally {
    backend.handle = originalHandle
  }

  const blocked = async () => false
  setFlusher(blocked, () => true, () => {})
  const pBlocked = removeBoardColumn(col1)
  await resolveDialog(true)
  await pBlocked
  assert.ok(backend.data.columns.has(col1))
  assert.ok(backend.data.notes.get(note) && !backend.data.notes.get(note).deleted)
  clearFlusher(blocked)

  backend.handle = (cmd, args) => {
    if (cmd === 'delete_column') throw new Error('delete column boom')
    return originalHandle(cmd, args)
  }
  try {
    const p = removeBoardColumn(col2)
    await resolveDialog(true)
    await new Promise((r) => setTimeout(r, 0))
    assert.equal(dialog.title, '删除列失败')
    await resolveDialog(true)
    await p
    assert.ok(backend.data.columns.has(col2))
  } finally {
    backend.handle = originalHandle
  }

  const emptyBoard = backend.seedBoard('Empty')
  await refreshBoards()
  setFlusher(blocked, () => true, () => {})
  await refreshBoards()
  const boardWithCard = backend.seedBoard('WithCard')
  const col3 = backend.seedColumn(boardWithCard, 'C3')
  const note3 = backend.seedNote('N3')
  backend.seedCard(col3, note3)
  await refreshBoards()
  assert.equal(await deleteBoardContents(boardWithCard), false)
  clearFlusher(blocked)

  backend.handle = (cmd, args) => {
    if (cmd === 'delete_board') throw new Error('delete board boom')
    return originalHandle(cmd, args)
  }
  try {
    const p = deleteBoardContents(emptyBoard)
    await new Promise((r) => setTimeout(r, 0))
    assert.equal(dialog.title, '删除看板失败')
    await resolveDialog(true)
    assert.equal(await p, false)
  } finally {
    backend.handle = originalHandle
  }
})

test('removeBoardSelection flush failure and backend error paths', async () => {
  const board = backend.seedBoard('B')
  const col = backend.seedColumn(board, 'C')
  const note = backend.seedNote('N')
  const card = backend.seedCard(col, note)
  await refreshBoards()
  await refreshTree()
  const blocked = async () => false
  setFlusher(blocked, () => true, () => {})
  assert.equal(await removeBoardSelection([board], [], []), false)
  clearFlusher(blocked)
  assert.ok(backend.data.boards.has(board))
  assert.ok(!backend.data.notes.get(note).deleted)

  const originalHandle = backend.handle
  backend.handle = (cmd, args) => {
    if (cmd === 'delete_card') throw new Error('card boom')
    return originalHandle(cmd, args)
  }
  try {
    const p = removeBoardSelection([], [], [card])
    await new Promise((r) => setTimeout(r, 0))
    assert.equal(dialog.title, '移除失败')
    await resolveDialog(true)
    assert.equal(await p, false)
    assert.ok(backend.data.cards.has(card))
  } finally {
    backend.handle = originalHandle
  }
})

test('chat session error paths and guards', async () => {
  const originalHandle = backend.handle
  assert.equal(await renameChatSession(1, '   '), false)
  assert.equal(await refreshChatSessions(true), true)

  for (const [cmd, call, title, expected] of [
    ['list_chat_sessions', () => refreshChatSessions(), '加载对话历史失败', false],
    ['create_chat_session', () => newChatSession(), '新建对话失败', null],
    ['rename_chat_session', async () => {
      await newChatSession()
      return renameChatSession(state.chatCurrentId, '新名')
    }, '重命名失败', false],
    ['delete_chat_session', async () => {
      await newChatSession()
      return deleteChatSession(state.chatCurrentId)
    }, '删除对话失败', false],
    ['list_chat_messages', () => {
      state.chatCurrentId = 123
      return selectChatSession(123)
    }, '加载对话失败', false]
  ]) {
    resetStore()
    await nextTick()
    backend.reset()
    invokeLog.length = 0
    backend.handle = (c, args) => {
      if (c === cmd) throw new Error('boom')
      return originalHandle(c, args)
    }
    try {
      const p = call()
      await new Promise((r) => setTimeout(r, 0))
      assert.equal(dialog.title, title)
      await resolveDialog(true)
      assert.equal(await p, expected)
    } finally {
      backend.handle = originalHandle
    }
  }

  const first = await newChatSession()
  state.chatLoading = true
  assert.equal(await selectChatSession(1), false)
  assert.equal(await newChatSession(), null)
  assert.equal(await deleteChatSession(1), false)
  assert.equal(await recallChatMessage(1), false)
  assert.equal(await editChatMessage(1, 'x'), false)
  state.chatLoading = false

  const id2 = await newChatSession()
  await sendChatMessage('一')
  await new Promise((r) => setTimeout(r, 0))
  await sendChatMessage('二')
  await new Promise((r) => setTimeout(r, 0))
  assert.equal(await recallChatMessage(first), false)
  const assistant = state.chatMessages.find((m) => m.role === 'assistant')
  assert.equal(await recallChatMessage(assistant.id), false)
  assert.equal(await editChatMessage(assistant.id, 'x'), false)
  assert.equal(await editChatMessage(state.chatMessages[0].id, '   '), false)
  await deleteChatSession(first)
  assert.equal(state.chatCurrentId, id2)
})

test('recall and edit chat failure paths alert and keep messages', async () => {
  await sendChatMessage('原问题')
  await new Promise((r) => setTimeout(r, 0))
  const userId = state.chatMessages[0].id
  const originalHandle = backend.handle
  backend.handle = (cmd, args) => {
    if (cmd === 'truncate_chat_messages') throw new Error('truncate boom')
    return originalHandle(cmd, args)
  }
  try {
    const p1 = recallChatMessage(userId)
    await new Promise((r) => setTimeout(r, 0))
    assert.equal(dialog.title, '撤回失败')
    await resolveDialog(true)
    assert.equal(await p1, false)
    const p2 = editChatMessage(userId, '新问题')
    await new Promise((r) => setTimeout(r, 0))
    assert.equal(dialog.title, '修改失败')
    await resolveDialog(true)
    assert.equal(await p2, false)
    assert.equal(state.chatMessages.length, 2)
  } finally {
    backend.handle = originalHandle
  }
})

test('sendChatMessage error, degraded, tool failure and empty answer paths', async () => {
  const originalHandle = backend.handle
  assert.equal(await sendChatMessage('   '), false)
  state.chatLoading = true
  assert.equal(await sendChatMessage('hi'), false)
  state.chatLoading = false

  backend.handle = (cmd, args) => {
    if (cmd === 'create_chat_session') throw new Error('session boom')
    return originalHandle(cmd, args)
  }
  try {
    const p = sendChatMessage('你好')
    await new Promise((r) => setTimeout(r, 0))
    assert.equal(dialog.title, '新建对话失败')
    await resolveDialog(true)
    assert.equal(await p, false)
    assert.equal(state.chatLoading, false)
  } finally {
    backend.handle = originalHandle
  }

  const sid = await newChatSession()
  backend.handle = (cmd, args) => {
    if (cmd === 'add_chat_message' && args.role === 'user') throw new Error('add boom')
    return originalHandle(cmd, args)
  }
  try {
    const ok = await sendChatMessage('失败的消息')
    assert.equal(ok, true)
    assert.ok(state.chatMessages.some((m) => m.error && m.content.includes('add boom')))
    assert.equal(state.chatLoading, false)
  } finally {
    backend.handle = originalHandle
  }

  state.chatMessages = []
  backend.handle = (cmd, args) => {
    if (cmd === 'ai_chat_tools') throw new Error('no tools')
    if (cmd === 'ai_chat') {
      if (args.messages?.[0]?.content?.includes('生成简短标题')) return '标题'
      return '普通回答'
    }
    return originalHandle(cmd, args)
  }
  try {
    await sendChatMessage('普通问题')
    await new Promise((r) => setTimeout(r, 0))
    const last = state.chatMessages.at(-1)
    assert.ok(last.content.includes('普通回答'))
    assert.ok(last.content.includes('降级为普通回答'))
  } finally {
    backend.handle = originalHandle
  }

  state.chatMessages = []
  let rounds = 0
  backend.handle = (cmd, args) => {
    if (cmd === 'ai_chat_tools') {
      rounds++
      if (rounds === 1) {
        return {
          content: '',
          tool_calls: [{ id: 'c', name: 'list_notes', arguments: '{}' }]
        }
      }
      if (rounds === 2) throw new Error('round two boom')
      return { content: '', tool_calls: [] }
    }
    return originalHandle(cmd, args)
  }
  try {
    await sendChatMessage('再试一次')
    assert.ok(state.chatMessages.some((m) => m.error && m.content.includes('round two boom')))
  } finally {
    backend.handle = originalHandle
  }

  state.chatMessages = []
  let finalSeen = false
  backend.handle = (cmd, args) => {
    if (cmd === 'ai_chat_tools') {
      if ((args.tools || []).length === 0) {
        finalSeen = true
        return { content: '', tool_calls: [] }
      }
      return {
        content: '',
        tool_calls: [{ id: 'c', name: 'list_notes', arguments: '{}' }]
      }
    }
    return originalHandle(cmd, args)
  }
  try {
    await sendChatMessage('空回答')
    assert.equal(finalSeen, true)
    assert.equal(state.chatMessages.at(-1).content, '操作已完成。')
  } finally {
    backend.handle = originalHandle
  }
  assert.ok(sid)
})

test('sendChatMessage image request nudges after image_search without valid tool call', async () => {
  await newChatSession()
  const originalHandle = backend.handle
  let rounds = 0
  let secondMessages = null
  backend.handle = (cmd, args) => {
    if (cmd === 'ai_chat_tools') {
      rounds++
      if (rounds === 1) {
        return {
          content: '',
          tool_calls: [
            { id: 'img', name: 'image_search', arguments: JSON.stringify({ query: '猫' }) }
          ]
        }
      }
      if (rounds === 2) return { content: '这是图片说明', tool_calls: [] }
      secondMessages = args.messages
      return { content: '最终回答', tool_calls: [] }
    }
    return originalHandle(cmd, args)
  }
  try {
    await sendChatMessage('帮我找一张配图')
    assert.equal(rounds, 3)
    const nudge = secondMessages.find((m) => m.role === 'user' && m.content.includes('image_search'))
    assert.ok(nudge)
    assert.ok(nudge.content.includes('配图必须使用 image_search 返回的真实图片 URL'))
    assert.ok(state.chatMessages.at(-1).content.includes('最终回答'))
  } finally {
    backend.handle = originalHandle
  }
})

test('AI read tools return notes, search, web/image results and board info', async () => {
  const note = backend.seedNote('Alpha 笔记', null, { content: 'hello alpha content' })
  const child = backend.seedNote('Child', note)
  const board = backend.seedBoard('主看板')
  const col = backend.seedColumn(board, '待办')
  backend.seedCard(col, note)
  await refreshBoards()
  await refreshTree()
  await newChatSession()
  const originalHandle = backend.handle
  let secondMessages = null
  const calls = [
    { id: '1', name: 'list_notes', arguments: '{}' },
    { id: '2', name: 'search_notes', arguments: JSON.stringify({ query: 'alpha' }) },
    { id: '3', name: 'search_notes', arguments: JSON.stringify({ query: '  ' }) },
    { id: '4', name: 'read_note', arguments: JSON.stringify({ note_id: note }) },
    { id: '5', name: 'read_note', arguments: JSON.stringify({ note_id: 999 }) },
    { id: '6', name: 'read_note', arguments: JSON.stringify({ note_id: 'x' }) },
    { id: '7', name: 'web_search', arguments: JSON.stringify({ query: 'rust' }) },
    { id: '8', name: 'web_search', arguments: JSON.stringify({ query: '' }) },
    { id: '9', name: 'image_search', arguments: JSON.stringify({ query: 'cat' }) },
    { id: '10', name: 'image_search', arguments: JSON.stringify({ query: '' }) },
    { id: '11', name: 'list_boards', arguments: '{}' },
    { id: '12', name: 'get_board', arguments: '{}' },
    { id: '13', name: 'get_board', arguments: JSON.stringify({ board_id: board }) },
    { id: '14', name: 'get_board', arguments: JSON.stringify({ board_id: 999 }) },
    { id: '15', name: 'get_board', arguments: JSON.stringify({ board_id: 'x' }) },
    { id: '16', name: 'unknown_tool', arguments: '{}' },
    { id: '17', name: 'list_notes', arguments: 'not json' }
  ]
  let rounds = 0
  backend.handle = (cmd, args) => {
    if (cmd === 'ai_chat_tools') {
      rounds++
      if (rounds === 1) return { content: '', tool_calls: calls }
      secondMessages = args.messages
      return { content: '工具已调用', tool_calls: [] }
    }
    return originalHandle(cmd, args)
  }
  try {
    await sendChatMessage('检查工具')
    const results = secondMessages
      .filter((m) => m.role === 'tool')
      .map((m) => JSON.parse(m.content))
    assert.equal(results.length, calls.length)
    assert.equal(results[0].total >= 2, true)
    assert.ok(results[0].notes.some((n) => n.id === note))
    assert.equal(results[1].hits[0].id, note)
    assert.equal(results[2].error, 'query 不能为空')
    assert.equal(results[3].id, note)
    assert.equal(results[3].children[0].id, child)
    assert.equal(results[4].error, '笔记不存在或在回收站中')
    assert.equal(results[5].error, 'note_id 必须是整数')
    assert.equal(results[6].results[0].url, 'https://example.com')
    assert.equal(results[7].error, 'query 不能为空')
    assert.equal(results[8].images[0].url, 'https://img.example.com/a.jpg')
    assert.equal(results[8].images[0].thumbnail, 'https://img.example.com/t.jpg')
    assert.equal(results[9].error, 'query 不能为空')
    assert.equal(results[10].boards[0].id, board)
    assert.equal(results[11].boards[0].columns[0].id, col)
    assert.equal(results[11].boards[0].cards[0].note_id, note)
    assert.equal(results[12].boards[0].name, '主看板')
    assert.equal(results[13].error, '看板不存在')
    assert.equal(results[14].error, 'board_id 必须是整数')
    assert.equal(results[15].error, '未知工具：unknown_tool')
    assert.equal(results[16].error, '工具参数不是有效的 JSON 对象')
  } finally {
    backend.handle = originalHandle
  }
})

test('AI read tools skip invalid urls, dedupe sources and surface thrown errors', async () => {
  await newChatSession()
  const originalHandle = backend.handle
  let secondMessages = null
  let rounds = 0
  backend.handle = (cmd, args) => {
    if (cmd === 'ai_chat_tools') {
      rounds++
      if (rounds === 1) {
        return {
          content: '',
          tool_calls: [
            { id: 'a', name: 'web_search', arguments: JSON.stringify({ query: 'q' }) },
            { id: 'b', name: 'web_search', arguments: JSON.stringify({ query: 'q2' }) },
            { id: 'c', name: 'image_search', arguments: JSON.stringify({ query: 'x' }) }
          ]
        }
      }
      secondMessages = args.messages
      return { content: '完成', tool_calls: [] }
    }
    if (cmd === 'web_search') {
      return [
        { title: '有效', url: 'https://a.test', snippet: 's', content: 'c' },
        { title: '无链接', url: '', snippet: '', content: '' },
        { title: '重复', url: 'https://a.test', snippet: '', content: '' }
      ]
    }
    if (cmd === 'image_search') throw new Error('image boom')
    return originalHandle(cmd, args)
  }
  try {
    await sendChatMessage('搜索资料')
    const results = secondMessages
      .filter((m) => m.role === 'tool')
      .map((m) => JSON.parse(m.content))
    assert.equal(results[0].results.length, 2)
    assert.equal(results[0].results[0].citation, results[0].results[1].citation)
    assert.equal(results[1].results[0].citation, results[0].results[0].citation)
    assert.ok(results[2].error.includes('image boom'))
    const sources = state.chatMessages.at(-1).sources
    assert.equal(sources.filter((s) => s.url === 'https://a.test').length, 1)
  } finally {
    backend.handle = originalHandle
  }
})

async function runAssistantTool(name, args, approve = true, failCmd = null) {
  if (state.chatCurrentId == null) await newChatSession()
  let rounds = 0
  let toolMessages = []
  const originalHandle = backend.handle
  backend.handle = (cmd, a) => {
    if (cmd === 'ai_chat_tools') {
      rounds++
      if (rounds === 1) {
        return {
          content: '',
          tool_calls: [
            {
              id: 'call_t',
              name,
              arguments: typeof args === 'string' ? args : JSON.stringify(args)
            }
          ]
        }
      }
      toolMessages = a.messages
        .filter((m) => m.role === 'tool')
        .map((m) => JSON.parse(m.content))
      return { content: '操作完成', tool_calls: [] }
    }
    if (failCmd && cmd === failCmd) throw new Error('execute boom')
    return originalHandle(cmd, a)
  }
  try {
    const p = sendChatMessage('执行操作')
    await new Promise((r) => setTimeout(r, 0))
    const confirm = [...state.chatMessages]
      .reverse()
      .find((m) => m.role === 'confirm' && m.pending)
    if (confirm) resolveToolConfirm(confirm.id, approve)
    await p
    await new Promise((r) => setTimeout(r, 0))
    return { confirm, toolMessages }
  } finally {
    backend.handle = originalHandle
  }
}

test('AI board and column tools validate arguments and apply confirmed mutations', async () => {
  const board = backend.seedBoard('旧板')
  const col = backend.seedColumn(board, '列一')
  const note = backend.seedNote('笔记一')
  backend.seedCard(col, note)
  await refreshBoards()
  await refreshTree()

  let res = await runAssistantTool('create_board', { name: '   ' })
  assert.equal(res.confirm, undefined)
  assert.match(res.toolMessages[0].error, /看板名称不能为空/)

  res = await runAssistantTool('create_board', { name: '取消板' }, false)
  assert.equal(res.confirm.status, 'cancelled')
  assert.equal(res.toolMessages[0].cancelled, true)
  assert.ok(![...backend.data.boards.values()].some((b) => b.name === '取消板'))

  res = await runAssistantTool('create_board', { name: '新板' }, true, 'create_board')
  assert.equal(res.confirm.status, 'error')
  assert.ok(res.confirm.resultText.includes('execute boom'))
  assert.match(res.toolMessages[0].error, /execute boom/)

  res = await runAssistantTool('create_board', { name: '新板' })
  assert.equal(res.confirm.status, 'done')
  const newBoard = [...backend.data.boards.values()].find((b) => b.name === '新板')
  assert.ok(newBoard)

  res = await runAssistantTool('rename_board', { board_id: 'x', name: 'A' })
  assert.match(res.toolMessages[0].error, /board_id 必须是整数/)
  res = await runAssistantTool('rename_board', { board_id: 999, name: 'A' })
  assert.match(res.toolMessages[0].error, /看板不存在/)
  res = await runAssistantTool('rename_board', { board_id: newBoard.id, name: '  ' })
  assert.match(res.toolMessages[0].error, /看板名称不能为空/)
  res = await runAssistantTool('rename_board', { board_id: newBoard.id, name: '新板' })
  assert.match(res.toolMessages[0].error, /看板名称未变化/)
  res = await runAssistantTool('rename_board', { board_id: newBoard.id, name: '改名板' })
  assert.equal(res.confirm.status, 'done')
  assert.equal(backend.data.boards.get(newBoard.id).name, '改名板')

  res = await runAssistantTool('create_column', { board_id: 'x', name: 'X' })
  assert.match(res.toolMessages[0].error, /board_id 必须是整数/)
  res = await runAssistantTool('create_column', { board_id: newBoard.id, name: ' ' })
  assert.match(res.toolMessages[0].error, /列名称不能为空/)
  res = await runAssistantTool('create_column', { board_id: 999, name: '列' })
  assert.match(res.toolMessages[0].error, /看板不存在/)
  res = await runAssistantTool('create_column', { board_id: newBoard.id, name: '新列' })
  assert.equal(res.confirm.status, 'done')
  const newCol = res.toolMessages[0].column_id
  assert.ok(backend.data.columns.has(newCol))

  res = await runAssistantTool('rename_column', { column_id: 'x', name: 'X' })
  assert.match(res.toolMessages[0].error, /column_id 必须是整数/)
  res = await runAssistantTool('rename_column', { column_id: newCol, name: '' })
  assert.match(res.toolMessages[0].error, /列名称不能为空/)
  res = await runAssistantTool('rename_column', { column_id: 9999, name: 'X' })
  assert.match(res.toolMessages[0].error, /列不存在/)
  res = await runAssistantTool('rename_column', { column_id: newCol, name: '新列' })
  assert.match(res.toolMessages[0].error, /列名称未变化/)
  res = await runAssistantTool('rename_column', { column_id: newCol, name: '改名列' })
  assert.equal(res.confirm.status, 'done')
  assert.equal(backend.data.columns.get(newCol).name, '改名列')

  res = await runAssistantTool('delete_column', { column_id: 'x' })
  assert.match(res.toolMessages[0].error, /column_id 必须是整数/)
  res = await runAssistantTool('delete_column', { column_id: 9999 })
  assert.match(res.toolMessages[0].error, /列不存在/)
  res = await runAssistantTool('delete_column', { column_id: newCol })
  assert.equal(res.confirm.status, 'done')
  assert.ok(!backend.data.columns.has(newCol))

  res = await runAssistantTool('delete_board', { board_id: 'x' })
  assert.match(res.toolMessages[0].error, /board_id 必须是整数/)
  res = await runAssistantTool('delete_board', { board_id: 999 })
  assert.match(res.toolMessages[0].error, /看板不存在/)
})

test('AI card tools validate and handle create, move and remove semantics', async () => {
  const board = backend.seedBoard('卡板')
  const col1 = backend.seedColumn(board, '列一')
  const col2 = backend.seedColumn(board, '列二')
  const note = backend.seedNote('笔记')
  const card1 = backend.seedCard(col1, note)
  const card2 = backend.seedCard(col1, note)
  const card3 = backend.seedCard(col2, note)
  await refreshBoards()
  await refreshTree()

  let res = await runAssistantTool('create_card', { column_id: 'x', note_id: note })
  assert.match(res.toolMessages[0].error, /column_id 和 note_id 必须是整数/)
  res = await runAssistantTool('create_card', { column_id: 9999, note_id: note })
  assert.match(res.toolMessages[0].error, /列不存在/)
  res = await runAssistantTool('create_card', { column_id: col1, note_id: 9999 })
  assert.match(res.toolMessages[0].error, /笔记不存在或在回收站中/)
  res = await runAssistantTool('create_card', { column_id: col1, note_id: note })
  assert.equal(res.confirm.status, 'done')
  const createdCard = res.toolMessages[0].card_id
  assert.ok(backend.data.cards.has(createdCard))

  res = await runAssistantTool('move_card', { card_id: 'x', column_id: col1 })
  assert.match(res.toolMessages[0].error, /card_id 和 column_id 必须是整数/)
  res = await runAssistantTool('move_card', { card_id: card1, column_id: col1, before_card_id: 'x' })
  assert.match(res.toolMessages[0].error, /before_card_id 必须是整数/)
  res = await runAssistantTool('move_card', { card_id: 9999, column_id: col1 })
  assert.match(res.toolMessages[0].error, /卡片不存在或对应笔记在回收站中/)
  res = await runAssistantTool('move_card', { card_id: card1, column_id: 9999 })
  assert.match(res.toolMessages[0].error, /目标列不存在/)
  res = await runAssistantTool('move_card', {
    card_id: card1,
    column_id: col2,
    before_card_id: card3
  })
  assert.equal(res.confirm.status, 'done')
  assert.ok(res.confirm.message.includes('置于卡片'))
  assert.equal(backend.data.cards.get(card1).column_id, col2)
  res = await runAssistantTool('move_card', {
    card_id: card2,
    column_id: col2,
    before_card_id: card1
  })
  assert.equal(res.confirm.status, 'done')
  assert.ok(res.confirm.message.includes('置于卡片'))
  res = await runAssistantTool('move_card', {
    card_id: card2,
    column_id: col2,
    before_card_id: card2
  })
  assert.equal(res.confirm.status, 'done')
  assert.ok(res.confirm.message.includes('末尾'))
  const otherColCard = backend.seedCard(col1, note)
  res = await runAssistantTool('move_card', {
    card_id: otherColCard,
    column_id: col2,
    before_card_id: card1
  })
  assert.equal(res.confirm.status, 'done')

  res = await runAssistantTool('delete_card', { card_id: 'x' })
  assert.match(res.toolMessages[0].error, /card_id 必须是整数/)
  res = await runAssistantTool('delete_card', { card_id: 9999 })
  assert.match(res.toolMessages[0].error, /卡片不存在/)
  res = await runAssistantTool('delete_card', { card_id: createdCard })
  assert.equal(res.confirm.status, 'done')
  assert.ok(!backend.data.cards.has(createdCard))
  assert.ok(!backend.data.notes.get(note).deleted)

  const boardNote = backend.handle('create_board_note', { columnId: col1 })
  await refreshBoards()
  await refreshTree()
  const boardCard = [...backend.data.cards.values()].find((c) => c.note_id === boardNote)
  res = await runAssistantTool('delete_card', { card_id: boardCard.id })
  assert.equal(res.confirm.status, 'done')
  assert.ok(res.confirm.message.includes('看板专属'))
  assert.equal(state.flat.find((n) => n.id === boardNote).board_only, false)
})

test('AI note tools validate input and update current editor state', async () => {
  const parent = backend.seedNote('父笔记')
  const target = backend.seedNote('原标题', null, { content: '旧内容' })
  await refreshTree()
  await openNote(target)

  let res = await runAssistantTool('create_note', {
    title: '图',
    content: '![图]()'
  })
  assert.match(res.toolMessages[0].error, /空白或占位图片链接/)
  res = await runAssistantTool('create_note', {
    title: '子',
    content: 'x',
    parent_id: 'x'
  })
  assert.match(res.toolMessages[0].error, /parent_id 必须是整数/)
  res = await runAssistantTool('create_note', {
    title: '子',
    content: 'x',
    parent_id: 9999
  })
  assert.match(res.toolMessages[0].error, /父笔记不存在/)
  res = await runAssistantTool('create_note', { title: '', content: '' })
  assert.equal(res.confirm.status, 'done')
  assert.ok(res.confirm.message.includes('根级笔记'))
  assert.ok(res.confirm.message.includes('（空内容）'))
  const rootNoteId = res.toolMessages[0].note_id
  assert.equal(backend.data.notes.get(rootNoteId).title, '未命名笔记')
  res = await runAssistantTool('create_note', {
    title: '子笔记',
    content: '内容',
    parent_id: parent
  })
  assert.equal(res.confirm.status, 'done')
  assert.ok(res.confirm.message.includes('作为《父笔记》的子笔记'))
  assert.equal(res.toolMessages[0].parent_id, parent)

  res = await runAssistantTool('append_note', { note_id: 'x', content: '追加' })
  assert.match(res.toolMessages[0].error, /note_id 必须是整数/)
  res = await runAssistantTool('append_note', { note_id: target, content: '   ' })
  assert.match(res.toolMessages[0].error, /追加内容不能为空/)
  res = await runAssistantTool('append_note', { note_id: target, content: '![x](placeholder)' })
  assert.match(res.toolMessages[0].error, /空白或占位图片链接/)
  res = await runAssistantTool('append_note', { note_id: 9999, content: '追加' })
  assert.match(res.toolMessages[0].error, /笔记不存在/)
  res = await runAssistantTool('append_note', { note_id: target, content: '追加内容' })
  assert.equal(res.confirm.status, 'done')
  assert.equal(res.toolMessages[0].title, '原标题')
  assert.equal(state.note.content, '旧内容\n\n追加内容\n')
  assert.equal(backend.data.notes.get(target).content, '旧内容\n\n追加内容\n')

  res = await runAssistantTool('overwrite_note', { note_id: 'x' })
  assert.match(res.toolMessages[0].error, /note_id 必须是整数/)
  res = await runAssistantTool('overwrite_note', { note_id: target })
  assert.match(res.toolMessages[0].error, /content 和 title 至少提供一个/)
  res = await runAssistantTool('overwrite_note', { note_id: target, title: null, content: null })
  assert.match(res.toolMessages[0].error, /content 和 title 至少提供一个/)
  res = await runAssistantTool('overwrite_note', { note_id: 9999, content: 'x' })
  assert.match(res.toolMessages[0].error, /笔记不存在/)
  res = await runAssistantTool('overwrite_note', { note_id: target, content: '![x]()' })
  assert.match(res.toolMessages[0].error, /空白或占位图片链接/)
  res = await runAssistantTool('overwrite_note', {
    note_id: target,
    title: null,
    content: '覆盖内容'
  })
  assert.equal(res.confirm.status, 'done')
  assert.equal(backend.data.notes.get(target).title, '原标题')
  assert.equal(state.note.title, '原标题')
  assert.equal(state.note.content, '覆盖内容\n')
  res = await runAssistantTool('overwrite_note', {
    note_id: target,
    title: '新标题',
    content: '再覆盖'
  })
  assert.equal(res.confirm.status, 'done')
  assert.ok(res.confirm.message.includes('并改名为《新标题》'))
  assert.equal(state.note.title, '新标题')
  assert.equal(state.note.content, '再覆盖\n')
  assert.equal(res.toolMessages[0].title, '新标题')
  res = await runAssistantTool('overwrite_note', { note_id: target, title: '只改标题' })
  assert.equal(res.confirm.status, 'done')
  assert.equal(state.note.title, '只改标题')
  assert.equal(state.note.content, '再覆盖\n')
})

test('resolveToolConfirm ignores unknown ids and mutation errors surface in cards', async () => {
  assert.doesNotThrow(() => resolveToolConfirm('missing', true))
  const board = backend.seedBoard('B')
  await refreshBoards()
  const originalHandle = backend.handle
  let rounds = 0
  backend.handle = (cmd, args) => {
    if (cmd === 'ai_chat_tools') {
      rounds++
      if (rounds === 1) {
        return {
          content: '',
          tool_calls: [
            { id: 'x', name: 'create_board', arguments: JSON.stringify({ name: '失败板' }) }
          ]
        }
      }
      return { content: '失败已处理', tool_calls: [] }
    }
    if (cmd === 'create_board') throw new Error('board write failed')
    return originalHandle(cmd, args)
  }
  await newChatSession()
  try {
    const p = sendChatMessage('新建失败板')
    await new Promise((r) => setTimeout(r, 0))
    const confirm = [...state.chatMessages].reverse().find((m) => m.role === 'confirm')
    assert.ok(confirm)
    resolveToolConfirm(confirm.id, true)
    await p
    assert.equal(confirm.status, 'error')
    assert.ok(confirm.resultText.includes('board write failed'))
    assert.ok(state.chatMessages.at(-1).content)
    assert.ok(![...backend.data.boards.values()].some((b) => b.name === '失败板'))
    assert.ok(backend.data.boards.has(board))
  } finally {
    backend.handle = originalHandle
  }
})

test('study session error paths, guards and message flows', async () => {
  assert.equal(await createStudySession({ title: '   ' }), null)
  assert.equal(await startStudy(), false)
  const originalHandle = backend.handle

  backend.handle = (cmd, args) => {
    if (cmd === 'ai_chat') throw new Error('naming failed')
    return originalHandle(cmd, args)
  }
  try {
    const id = await createStudySession({ title: 'Rust 入门', goal: '  ', rootNoteId: null })
    assert.ok(id)
    await new Promise((r) => setTimeout(r, 0))
    assert.equal(state.studySession.root_note_id != null, true)
    assert.equal(state.note.title, 'Rust 入门')
  } finally {
    backend.handle = originalHandle
  }

  backend.handle = (cmd, args) => {
    if (cmd === 'create_note') throw new Error('note boom')
    return originalHandle(cmd, args)
  }
  try {
    const p = createStudySession({ title: '失败主题' })
    await new Promise((r) => setTimeout(r, 0))
    assert.equal(dialog.title, '新建学习笔记失败')
    await resolveDialog(true)
    assert.equal(await p, null)
  } finally {
    backend.handle = originalHandle
  }

  backend.handle = (cmd, args) => {
    if (cmd === 'create_study_session') throw new Error('study boom')
    return originalHandle(cmd, args)
  }
  try {
    const existing = backend.seedNote('已有笔记')
    const p = createStudySession({ title: '失败会话', rootNoteId: existing })
    await new Promise((r) => setTimeout(r, 0))
    assert.equal(dialog.title, '新建学习失败')
    await resolveDialog(true)
    assert.equal(await p, null)
  } finally {
    backend.handle = originalHandle
  }

  backend.handle = (cmd, args) => {
    if (cmd === 'list_study_sessions') throw new Error('sessions boom')
    return originalHandle(cmd, args)
  }
  try {
    const p = refreshStudySessions()
    await new Promise((r) => setTimeout(r, 0))
    assert.equal(dialog.title, '加载学习记录失败')
    await resolveDialog(true)
    assert.equal(await p, false)
  } finally {
    backend.handle = originalHandle
  }

  assert.equal(await renameStudySession(1, '  '), false)
  backend.handle = (cmd, args) => {
    if (cmd === 'rename_study_session') throw new Error('rename study boom')
    return originalHandle(cmd, args)
  }
  try {
    const p = renameStudySession(state.studyCurrentId || 1, '新主题')
    await new Promise((r) => setTimeout(r, 0))
    assert.equal(dialog.title, '重命名失败')
    await resolveDialog(true)
    assert.equal(await p, false)
  } finally {
    backend.handle = originalHandle
  }
})

test('study note opening, creation and repair error paths', async () => {
  const parent = backend.seedNote('父')
  const note = backend.seedNote('笔记', parent)
  await refreshTree()

  const blocked = async () => false
  setFlusher(blocked, () => true, () => {})
  assert.equal(await openStudyNote(note), false)
  clearFlusher(blocked)

  const originalHandle = backend.handle
  backend.handle = (cmd, args) => {
    if (cmd === 'get_note') throw new Error('get study boom')
    return originalHandle(cmd, args)
  }
  try {
    const p = openStudyNote(note)
    await new Promise((r) => setTimeout(r, 0))
    assert.equal(dialog.title, '打开笔记失败')
    await resolveDialog(true)
    assert.equal(await p, false)
  } finally {
    backend.handle = originalHandle
  }

  state.note = { id: 1 }
  state.currentId = 1
  state.backlinks = [{ id: 2 }]
  assert.equal(await openStudyNote(999), false)
  assert.equal(state.note, null)
  assert.equal(state.currentId, null)
  assert.deepEqual(state.backlinks, [])

  backend.handle = (cmd, args) => {
    if (cmd === 'backlinks') throw new Error('links boom')
    return originalHandle(cmd, args)
  }
  try {
    assert.equal(await openStudyNote(note), true)
    assert.equal(state.currentId, note)
    assert.deepEqual(state.backlinks, [])
    assert.equal(state.expanded[parent], true)
  } finally {
    backend.handle = originalHandle
  }

  // openStudyNote refreshes the tree when the note is not yet in flat
  state.flat = []
  assert.equal(await openStudyNote(note), true)

  backend.handle = (cmd, args) => {
    if (cmd === 'create_note') throw new Error('new study note boom')
    return originalHandle(cmd, args)
  }
  try {
    const p = newStudyNote(parent)
    await new Promise((r) => setTimeout(r, 0))
    assert.equal(dialog.title, '新建笔记失败')
    await resolveDialog(true)
    assert.equal(await p, null)
  } finally {
    backend.handle = originalHandle
  }

  const created = await newStudyNote(parent)
  assert.ok(created)
  assert.equal(state.currentId, created)
  assert.equal(state.expanded[parent], true)

  assert.equal(await repairStudyNote(999), false)
  state.studySession = { id: 999, title: '修复学习', root_note_id: note }
  backend.handle = (cmd, args) => {
    if (cmd === 'create_note') throw new Error('repair note boom')
    return originalHandle(cmd, args)
  }
  try {
    const p = repairStudyNote(999)
    await new Promise((r) => setTimeout(r, 0))
    assert.equal(dialog.title, '新建学习笔记失败')
    await resolveDialog(true)
    assert.equal(await p, false)
  } finally {
    backend.handle = originalHandle
  }
  backend.handle = (cmd, args) => {
    if (cmd === 'set_study_root_note') throw new Error('link boom')
    return originalHandle(cmd, args)
  }
  try {
    const p = repairStudyNote(999)
    await new Promise((r) => setTimeout(r, 0))
    assert.equal(dialog.title, '关联笔记失败')
    await resolveDialog(true)
    assert.equal(await p, false)
  } finally {
    backend.handle = originalHandle
  }
})

test('study message guards, stale sessions and failure alert paths', async () => {
  assert.equal(await sendStudyMessage('   '), false)
  state.studyLoading = true
  assert.equal(await sendStudyMessage('x'), false)
  assert.equal(await startStudy(), false)
  assert.equal(await recallStudyMessage(1), false)
  assert.equal(await editStudyMessage(1, 'x'), false)
  state.studyLoading = false
  assert.equal(await sendStudyMessage('没有会话'), false)
  assert.equal(await recallStudyMessage(1), false)
  assert.equal(await editStudyMessage(1, 'x'), false)

  const id = await createStudySession({ title: '学习', rootNoteId: null })
  await new Promise((r) => setTimeout(r, 0))
  assert.ok(id)
  await sendStudyMessage('回答')
  const lastUserId = [...state.studyMessages].reverse().find((m) => m.role === 'user').id
  assert.equal(await recallStudyMessage(999), false)
  assert.equal(await recallStudyMessage(state.studyMessages[0].id), false)
  assert.equal(await editStudyMessage(lastUserId, '  '), false)

  const originalHandle = backend.handle
  backend.handle = (cmd, args) => {
    if (cmd === 'truncate_study_messages') throw new Error('truncate study boom')
    return originalHandle(cmd, args)
  }
  try {
    const p1 = recallStudyMessage(lastUserId)
    await new Promise((r) => setTimeout(r, 0))
    assert.equal(dialog.title, '撤回失败')
    await resolveDialog(true)
    assert.equal(await p1, false)
    const p2 = editStudyMessage(lastUserId, '修改')
    await new Promise((r) => setTimeout(r, 0))
    assert.equal(dialog.title, '修改失败')
    await resolveDialog(true)
    assert.equal(await p2, false)
  } finally {
    backend.handle = originalHandle
  }

  const blocked = async () => false
  setFlusher(blocked, () => true, () => {})
  assert.equal(await sendStudyMessage('被阻止'), false)
  assert.equal(await startStudy(), false)
  clearFlusher(blocked)

  backend.handle = (cmd, args) => {
    if (cmd === 'study_notes_context') throw new Error('ctx boom')
    if (cmd === 'web_search') throw new Error('search boom')
    if (cmd === 'add_study_message') throw new Error('add study boom')
    return originalHandle(cmd, args)
  }
  try {
    const ok = await sendStudyMessage('会失败')
    assert.equal(ok, true)
    assert.ok(state.studyMessages.some((m) => m.error && m.content.includes('add study boom')))
  } finally {
    backend.handle = originalHandle
  }

  // startStudy failing in AI call records an error message and returns true
  state.studyMessages = []
  backend.handle = (cmd, args) => {
    if (cmd === 'ai_chat') throw new Error('study ai boom')
    return originalHandle(cmd, args)
  }
  try {
    const ok = await startStudy()
    assert.equal(ok, true)
    assert.ok(state.studyMessages.some((m) => m.error && m.content.includes('study ai boom')))
  } finally {
    backend.handle = originalHandle
  }

  // stale message load should not overwrite newer selection
  const id2 = await createStudySession({ title: '学习二', rootNoteId: null })
  await new Promise((r) => setTimeout(r, 0))
  await refreshStudySessions()
  assert.ok(id2)
  state.studyCurrentId = 999
  state.studySession = null
  state.studyMessages = [{ id: 123 }]
  await refreshStudySessions()
  assert.equal(state.studyCurrentId, null)
  assert.equal(state.studySession, null)
  assert.deepEqual(state.studyMessages, [])

  backend.handle = (cmd, args) => {
    if (cmd === 'delete_study_session') throw new Error('delete study boom')
    return originalHandle(cmd, args)
  }
  try {
    const p = deleteStudySession(id2)
    await new Promise((r) => setTimeout(r, 0))
    assert.equal(dialog.title, '删除学习记录失败')
    await resolveDialog(true)
    assert.equal(await p, false)
  } finally {
    backend.handle = originalHandle
  }

  // select missing session, flush failure, list error, loading guard
  assert.equal(await selectStudySession(999), false)
  state.studyLoading = true
  assert.equal(await selectStudySession(id2), false)
  state.studyLoading = false
  setFlusher(blocked, () => true, () => {})
  assert.equal(await selectStudySession(id2), false)
  clearFlusher(blocked)
  backend.handle = (cmd, args) => {
    if (cmd === 'list_study_messages') throw new Error('list study boom')
    return originalHandle(cmd, args)
  }
  try {
    const p = selectStudySession(id2)
    await new Promise((r) => setTimeout(r, 0))
    assert.equal(dialog.title, '加载学习记录失败')
    await resolveDialog(true)
    assert.equal(await p, false)
  } finally {
    backend.handle = originalHandle
  }
})

test('stale study selection response is ignored', async () => {
  const id1 = await createStudySession({ title: '一', rootNoteId: null })
  await new Promise((r) => setTimeout(r, 0))
  const id2 = await createStudySession({ title: '二', rootNoteId: null })
  await new Promise((r) => setTimeout(r, 0))
  await refreshStudySessions()
  const originalHandle = backend.handle
  let release
  backend.handle = (cmd, args) => {
    if (cmd === 'list_study_messages' && args.sessionId === id1) {
      return new Promise((resolve) => {
        release = () => resolve(originalHandle(cmd, args))
      })
    }
    return originalHandle(cmd, args)
  }
  try {
    const pOld = selectStudySession(id1)
    await new Promise((r) => setTimeout(r, 0))
    await selectStudySession(id2)
    state.studySession = { id: id2 }
    release()
    assert.equal(await pOld, false)
    assert.equal(state.studyCurrentId, id2)
  } finally {
    backend.handle = originalHandle
  }
})

test('delete current study session selects the next one; study start/rename work', async () => {
  const first = await createStudySession({ title: '一', rootNoteId: null })
  await new Promise((r) => setTimeout(r, 0))
  const second = await createStudySession({ title: '二', rootNoteId: null })
  await new Promise((r) => setTimeout(r, 0))
  await refreshStudySessions()
  await selectStudySession(first)
  await renameStudySession(first, '改名一')
  assert.equal(state.studySession.title, '改名一')
  await deleteStudySession(first)
  assert.equal(state.studyCurrentId, second)
  assert.equal(state.studySession.id, second)
  assert.equal(await deleteStudySession(second), true)
  assert.equal(state.studyCurrentId, null)

  // explicit root note and no-op startStudy when messages already exist
  const root = backend.seedNote('已有根')
  await refreshTree()
  const third = await createStudySession({ title: '三', goal: '目标', rootNoteId: root })
  await new Promise((r) => setTimeout(r, 0))
  assert.equal(state.studySession.root_note_id, root)
  assert.equal(state.currentId, root)
  assert.equal(await startStudy(), false)
  assert.ok(third)
})

test('graph settings watcher persists to localStorage', async () => {
  state.graphShowParents = true
  state.graphShowIsolated = true
  state.graphAnimate = true
  await nextTick()
  lsData.delete('notable.graphSettings')
  state.graphShowParents = false
  state.graphShowIsolated = false
  state.graphAnimate = false
  await nextTick()
  const saved = JSON.parse(lsData.get('notable.graphSettings'))
  assert.deepEqual(saved, { showParents: false, showIsolated: false, animate: false })
})

test('init tolerates corrupted localStorage session', async () => {
  const a = backend.seedNote('A')
  lsData.set('notable.session', '{bad json')
  await init()
  assert.equal(state.currentId, a)
})

test('closeTab saves pending note, refreshGraph failure alerts and title fallback works', async () => {
  const a = backend.seedNote('A')
  const b = backend.seedNote('B')
  await refreshTree()
  await openNote(a)
  await openNote(b)
  let flushes = 0
  const flusher = async () => {
    flushes++
    return true
  }
  setFlusher(flusher, () => true, () => {})
  const p = closeTab(b)
  await resolveDialog('save')
  await p
  assert.ok(flushes >= 1)
  assert.equal(state.currentId, a)
  assert.deepEqual(state.openTabs, [a])
  clearFlusher(flusher)

  const originalHandle = backend.handle
  backend.handle = (cmd, args) => {
    if (cmd === 'graph_data') throw new Error('graph boom')
    return originalHandle(cmd, args)
  }
  try {
    const pg = refreshGraph()
    await new Promise((r) => setTimeout(r, 0))
    assert.equal(dialog.title, '加载关系图谱失败')
    await resolveDialog(true)
    assert.equal(await pg, false)
    assert.equal(state.graphLoading, false)
  } finally {
    backend.handle = originalHandle
  }

  // title generation failure falls back to a truncated first question
  const id = 901
  backend.data.chatSessions.set(id, { id, title: '新对话', created_at: 1, updated_at: 1 })
  backend.data.chatMessages.push({
    id: 9010,
    session_id: id,
    role: 'user',
    content: '这是一个很长的问题需要回退为截断标题来展示',
    sources: [],
    created_at: 1
  })
  await refreshChatSessions()
  backend.handle = (cmd, args) => {
    if (cmd === 'ai_chat' && args.messages?.[0]?.content?.includes('生成简短标题')) {
      throw new Error('title boom')
    }
    return originalHandle(cmd, args)
  }
  try {
    await selectChatSession(id)
    await new Promise((r) => setTimeout(r, 0))
    assert.ok(state.chatSessions.find((s) => s.id === id).title.startsWith('这是一个很长的问题'))
  } finally {
    backend.handle = originalHandle
  }
})

test('AI tool preparation errors and blocked startStudy are handled', async () => {
  const board = backend.seedBoard('B')
  await refreshBoards()
  const res = await runAssistantTool(
    'rename_board',
    { board_id: board, name: '新名' },
    true,
    'list_boards'
  )
  assert.equal(res.confirm, undefined)
  assert.ok(res.toolMessages[0].error.includes('execute boom'))

  const id = await createStudySession({ title: '启动失败', rootNoteId: null })
  await new Promise((r) => setTimeout(r, 0))
  await refreshStudySessions()
  state.studyMessages = []
  const blocked = async () => false
  setFlusher(blocked, () => true, () => {})
  assert.equal(await startStudy(), false)
  assert.equal(state.studyLoading, false)
  clearFlusher(blocked)
  assert.ok(id)
})

test('persistNote preserves embedded HTML content', async () => {
  const id = backend.seedNote('HTML 笔记', null, { content: '' })
  await refreshTree()
  await openNote(id)
  const html =
    '<div style="color:red">标题</div>\n\n<span class="tag">内容</span>\n\n<iframe src="https://player.bilibili.com/player.html?bvid=BV1xx"></iframe>\n'
  const saved = await persistNote({ id, title: 'HTML 笔记', content: html })
  assert.equal(saved, html)
  assert.equal(backend.data.notes.get(id).content, html)
  await openNote(id)
  const note = backend.handle('get_note', { id })
  assert.equal(note.content, html)
})

test('openNote and refreshTree keep backlinks in sync and never leak previous note links', async () => {
  const target = backend.seedNote('目标')
  const source = backend.seedNote('来源', null, { content: `[目标](note:${target})` })
  await refreshTree()
  await openNote(target)
  assert.deepEqual(
    state.backlinks.map((n) => n.id),
    [source]
  )
  const originalHandle = backend.handle
  backend.handle = (cmd, args) => {
    if (cmd === 'backlinks') throw new Error('links boom')
    return originalHandle(cmd, args)
  }
  try {
    await openNote(source)
    assert.deepEqual(state.backlinks, [])
  } finally {
    backend.handle = originalHandle
  }
  await openNote(target)
  assert.deepEqual(
    state.backlinks.map((n) => n.id),
    [source]
  )
  backend.handle('delete_note', { id: source })
  await refreshTree()
  assert.equal(state.currentId, target)
  assert.deepEqual(state.backlinks, [])
})

test('removeBoardSelection ignores stale ids before calling delete commands', async () => {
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
  backend.seedCard(colA, n1)
  backend.seedCard(colB, n2)
  const c3 = backend.seedCard(colC, n3)
  const c4 = backend.seedCard(colD, n4)
  await refreshBoards()
  invokeLog.length = 0
  const ok = await removeBoardSelection(
    [b1, 999],
    [colB, colC, 998],
    [c3, c4, 997]
  )
  assert.equal(ok, true)
  assert.deepEqual(
    callsOf('delete_board').map((c) => c.args.id),
    [b1]
  )
  assert.deepEqual(
    callsOf('delete_column').map((c) => c.args.id),
    [colC]
  )
  assert.deepEqual(
    callsOf('delete_card').map((c) => c.args.id),
    [c4]
  )
  assert.ok(!backend.data.boards.has(b1))
  assert.ok(backend.data.boards.has(b2))
  assert.ok(backend.data.columns.has(colD))
  assert.ok(backend.data.notes.get(n4) && !backend.data.notes.get(n4).deleted)
})

test('refreshGraph ignores stale responses', async () => {
  const originalHandle = backend.handle
  let releaseOld
  let call = 0
  backend.handle = (cmd, args) => {
    if (cmd === 'graph_data') {
      call++
      if (call === 1) {
        return new Promise((resolve) => {
          releaseOld = () => resolve({ nodes: [{ id: 1, title: '旧' }], links: [] })
        })
      }
      return originalHandle(cmd, args)
    }
    return originalHandle(cmd, args)
  }
  try {
    const p1 = refreshGraph()
    await new Promise((r) => setTimeout(r, 0))
    assert.equal(state.graphLoading, true)
    backend.seedNote('新')
    assert.equal(await refreshGraph(), true)
    assert.equal(state.graphLoading, false)
    releaseOld()
    assert.equal(await p1, false)
    assert.equal(state.graphNodes.length, 1)
    assert.equal(state.graphNodes[0].title, '新')
  } finally {
    backend.handle = originalHandle
  }
})

test('openStudyNote ignores stale note loads from earlier selections', async () => {
  const root1 = backend.seedNote('根一')
  const root2 = backend.seedNote('根二')
  await refreshTree()
  const originalHandle = backend.handle
  let releaseFirst
  backend.handle = (cmd, args) => {
    if (cmd === 'get_note' && args.id === root1) {
      return new Promise((resolve) => {
        releaseFirst = () => resolve(originalHandle(cmd, args))
      })
    }
    return originalHandle(cmd, args)
  }
  try {
    const p1 = openStudyNote(root1)
    await new Promise((r) => setTimeout(r, 0))
    assert.equal(await openStudyNote(root2), true)
    releaseFirst()
    assert.equal(await p1, false)
    assert.equal(state.currentId, root2)
    assert.equal(state.note.id, root2)
  } finally {
    backend.handle = originalHandle
  }
})

test('init ignores non-object saved sessions and malformed tabs', async () => {
  const a = backend.seedNote('A')
  lsData.set('notable.session', JSON.stringify([1, 2]))
  await init()
  assert.equal(state.currentId, a)
  resetStore()
  lsData.set('notable.session', JSON.stringify({ tabs: 'oops', currentId: 5 }))
  await init()
  assert.equal(state.currentId, null)
  assert.deepEqual(state.openTabs, [])
})

test('new note creation aborts before touching backend when pending save fails', async () => {
  const a = backend.seedNote('A')
  await refreshTree()
  await openNote(a)
  const blocked = async () => false
  setFlusher(blocked, () => true, () => {})
  assert.equal(await newNote(null), null)
  assert.equal(await newStudyNote(a), null)
  assert.equal(await createBoardNote(1), null)
  assert.equal(await createStudySession({ title: '主题' }), null)
  assert.equal(await repairStudyNote(1), false)
  assert.equal(backend.data.notes.size, 1)
  assert.equal(callsOf('create_note').length, 0)
  assert.equal(callsOf('create_board_note').length, 0)
  assert.equal(callsOf('create_study_session').length, 0)
  clearFlusher(blocked)
})

test('closeTab clears current note when the next tab fails to load', async () => {
  const a = backend.seedNote('A')
  const b = backend.seedNote('B')
  await refreshTree()
  await openNote(a)
  await openNote(b)
  const originalHandle = backend.handle
  backend.handle = (cmd, args) => {
    if (cmd === 'get_note' && args.id === a) throw new Error('open boom')
    return originalHandle(cmd, args)
  }
  try {
    const p = closeTab(b)
    await new Promise((r) => setTimeout(r, 0))
    assert.equal(dialog.title, '打开笔记失败')
    await resolveDialog(true)
    await p
    assert.equal(state.currentId, null)
    assert.equal(state.note, null)
  } finally {
    backend.handle = originalHandle
  }
})

test('refreshBoards drops selected cards that no longer exist on current board', async () => {
  const b1 = backend.seedBoard('B1')
  const c1 = backend.seedColumn(b1, 'C1')
  const n1 = backend.seedNote('N1')
  const card = backend.seedCard(c1, n1)
  const b2 = backend.seedBoard('B2')
  const c2 = backend.seedColumn(b2, 'C2')
  const n2 = backend.seedNote('N2')
  backend.seedCard(c2, n2)
  await refreshBoards()
  state.boardId = b1
  await loadBoard(b1)
  state.boardBatchMode = true
  state.selectedCardIds = [card]
  backend.data.cards.delete(card)
  await refreshBoards()
  assert.deepEqual(state.selectedCardIds, [])
})

test('selectChatSession restores previous conversation when loading fails', async () => {
  const id1 = await newChatSession()
  await sendChatMessage('第一段')
  await new Promise((r) => setTimeout(r, 0))
  const id2 = await newChatSession()
  assert.equal(state.chatCurrentId, id2)
  const originalHandle = backend.handle
  backend.handle = (cmd, args) => {
    if (cmd === 'list_chat_messages' && args.sessionId === id1) throw new Error('load boom')
    return originalHandle(cmd, args)
  }
  try {
    const prevMessages = state.chatMessages
    const p = selectChatSession(id1)
    await new Promise((r) => setTimeout(r, 0))
    assert.equal(dialog.title, '加载对话失败')
    await resolveDialog(true)
    assert.equal(await p, false)
    assert.equal(state.chatCurrentId, id2)
    assert.equal(state.chatMessages, prevMessages)
  } finally {
    backend.handle = originalHandle
  }
})

test('refreshTree backlinks failure clears stale backlinks', async () => {
  const a = backend.seedNote('A')
  await refreshTree()
  await openNote(a)
  state.backlinks = [{ id: 99, title: '旧' }]
  const originalHandle = backend.handle
  backend.handle = (cmd, args) => {
    if (cmd === 'backlinks') throw new Error('links boom')
    return originalHandle(cmd, args)
  }
  try {
    await refreshTree()
    assert.deepEqual(state.backlinks, [])
  } finally {
    backend.handle = originalHandle
  }
})

test('autoSave defaults to false and persists preference', async () => {
  assert.equal(state.autoSave, false)
  state.autoSave = true
  await nextTick()
  assert.equal(lsData.get('notable.autoSave'), '1')
  state.autoSave = false
  await nextTick()
  assert.equal(lsData.get('notable.autoSave'), '0')
  state.autoSaveDelay = 5000
  await nextTick()
  assert.equal(lsData.get('notable.autoSaveDelay'), '5000')
})

test('AI tools hide AI-hidden notes and chat history containing hidden sources is frozen', async () => {
  const visible = backend.seedNote('公开', null, { content: '公开内容' })
  const hidden = backend.seedNote('秘密', null, { ai_visibility: 'private', content: '不应读取' })
  const child = backend.seedNote('继承隐藏', hidden)
  const allowed = backend.seedNote('例外可见', hidden, {
    ai_visibility: 'allow',
    content: '允许读取'
  })
  await refreshTree()

  let res = await runAssistantTool('read_note', { note_id: hidden })
  assert.match(res.toolMessages[0].error, /笔记不存在或在回收站中/)
  res = await runAssistantTool('read_note', { note_id: child })
  assert.match(res.toolMessages[0].error, /笔记不存在或在回收站中/)
  res = await runAssistantTool('read_note', { note_id: allowed })
  assert.equal(res.toolMessages[0].title, '例外可见')
  res = await runAssistantTool('read_note', { note_id: visible })
  assert.equal(res.toolMessages[0].title, '公开')

  res = await runAssistantTool('overwrite_note', { note_id: hidden, content: '篡改' }, true)
  assert.equal(res.confirm, undefined)
  assert.match(res.toolMessages[0].error, /笔记不存在或在回收站中/)
  assert.equal(backend.data.notes.get(hidden).content, '不应读取')

  await newChatSession()
  state.chatMessages = [{ id: 1, role: 'assistant', content: '旧回答', sources: [{ id: hidden, title: '秘密' }] }]
  const pending = sendChatMessage('继续')
  await new Promise((r) => setTimeout(r, 0))
  assert.equal(dialog.title, '此对话包含已隐藏笔记')
  await resolveDialog(true)
  assert.equal(await pending, false)
})

test('external md opened from CLI stays out of the note tree and opens in a tab', async () => {
  backend.data.externalContent = '# 临时文件\n\n内容'
  await refreshTree()
  const ok = await openExternalFile('C:/tmp/临时.md')
  assert.equal(ok, true)
  assert.equal(state.note.title, '临时')
  assert.match(state.note.content, /临时文件/)
  assert.ok(state.note.external_path)
  assert.equal(state.tree.length, 0)
  assert.ok(state.openTabs.includes(state.currentId))
})

test('MCP write requests go through the confirmation dialog before executing', async () => {
  const note = backend.seedNote('A', null, { content: '旧内容' })
  await refreshTree()
  const pending = handleMcpWriteRequest({
    request_id: 'req-1',
    client: '测试 Agent',
    tool: 'append_note',
    args: { note_id: note, content: '追加内容' },
    timeout_ms: 5000
  })
  await new Promise((r) => setTimeout(r, 0))
  assert.equal(dialog.open, true)
  assert.equal(dialog.title, 'MCP 写入请求')
  assert.match(dialog.message, /测试 Agent/)
  assert.match(dialog.message, /append_note/)
  assert.equal(backend.data.notes.get(note).content, '旧内容')
  await resolveDialog(true)
  await pending
  await new Promise((r) => setTimeout(r, 0))
  assert.match(backend.data.notes.get(note).content, /追加内容/)
  const resolved = invokeLog.filter((c) => c.cmd === 'resolve_mcp_write').pop()
  assert.ok(resolved)
  assert.equal(resolved.args.requestId, 'req-1')
  assert.equal(resolved.args.result.ok, true)
})
