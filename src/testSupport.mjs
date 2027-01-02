import assert from 'node:assert/strict'
import { dialog } from './dialog.js'

export const lsData = new Map()
globalThis.localStorage = {
  getItem: (k) => (lsData.has(k) ? lsData.get(k) : null),
  setItem: (k, v) => lsData.set(k, String(v)),
  removeItem: (k) => lsData.delete(k),
  clear: () => lsData.clear()
}

export { dialog }

export const invokeLog = []
export const tick = () => new Promise((resolve) => setImmediate(resolve))
export const callsOf = (cmd) => invokeLog.filter((c) => c.cmd === cmd)

function createBackend() {
  let data
  const fresh = () => ({
    notes: new Map(),
    boards: new Map(),
    columns: new Map(),
    cards: new Map(),
    chatSessions: new Map(),
    chatMessages: [],
    studySessions: new Map(),
    studyMessages: [],
    nextId: 1,
    clock: 1,
    deletedSeq: 1,
    externalContent: ''
  })
  data = fresh()
  const nextId = () => data.nextId++
  const now = () => data.clock++
  const active = (id) => {
    const note = data.notes.get(id)
    return note && !note.deleted ? note : null
  }
  const visibility = (note) => note.ai_visibility || 'inherit'
  const isVisible = (note) => {
    const chain = []
    for (let cur = note; cur; cur = cur.parent_id != null ? data.notes.get(cur.parent_id) : null) {
      chain.unshift(cur)
    }
    let hidden = false
    let visible = true
    for (const item of chain) {
      const value = visibility(item)
      if (value === 'allow') visible = true
      else if (value === 'deny' || value === 'private') visible = false
      else visible = !hidden
      hidden = hidden || value === 'private'
    }
    return visible
  }
  const meta = (note) => ({
    id: note.id,
    parent_id: note.parent_id,
    title: note.title,
    updated_at: note.updated_at,
    board_only: Boolean(note.board_only),
    ai_visibility: visibility(note),
    ai_visible: isVisible(note),
    external_path: note.external_path || null
  })
  const noteOut = (note) => ({
    ...meta(note),
    content: note.content
  })
  const childrenOf = (id) => [...data.notes.values()].filter((n) => n.parent_id === id)
  const sorted = (map, key, value) =>
    [...map.values()].filter((x) => x[key] === value).sort((a, b) => a.position - b.position || a.id - b.id)
  const subtree = (id, activeOnly) => {
    const out = []
    const walk = (nid) => {
      const note = data.notes.get(nid)
      if (!note || (activeOnly && note.deleted)) return
      out.push(nid)
      childrenOf(nid).forEach((child) => walk(child.id))
    }
    walk(id)
    return out
  }
  const promoteOrphans = () => {
    const used = new Set([...data.cards.values()].map((c) => c.note_id))
    for (const note of data.notes.values()) if (note.board_only && !used.has(note.id)) note.board_only = false
  }
  const parseLinks = (content) => {
    const ids = new Set()
    let rest = content || ''
    for (let pos = rest.indexOf('](note:'); pos >= 0; pos = rest.indexOf('](note:')) {
      const match = /^\d+/.exec(rest.slice(pos + 7))
      if (match && match[0].length <= 18) ids.add(Number(match[0]))
      rest = rest.slice(pos + 7)
    }
    return [...ids]
  }
  const links = (note) => (note._links = parseLinks(note.content))
  const addNote = (fields) => {
    const id = nextId()
    const note = {
      id,
      parent_id: null,
      title: '',
      content: '',
      updated_at: now(),
      board_only: false,
      ai_visibility: 'inherit',
      external_path: null,
      deleted: false,
      trash_root: null,
      ...fields
    }
    links(note)
    data.notes.set(id, note)
    return id
  }
  const chatMessage = (sessionId, role, content, sources = [], thinkingMs = 0) => {
    const session = data.chatSessions.get(sessionId)
    if (!session) throw new Error('session not found')
    const id = nextId()
    const time = now()
    data.chatMessages.push({
      id,
      session_id: sessionId,
      role,
      content,
      sources,
      thinking_ms: thinkingMs,
      created_at: time
    })
    if (role === 'user' && (!session.title.trim() || session.title === '新对话')) {
      session.title = content.trim().slice(0, 30)
    }
    session.updated_at = time
    return id
  }
  const studyMessage = (sessionId, role, content, sources = [], thinkingMs = 0, progress = null) => {
    const session = data.studySessions.get(sessionId)
    if (!session) throw new Error('session not found')
    const id = nextId()
    const time = now()
    data.studyMessages.push({
      id,
      session_id: sessionId,
      role,
      content,
      sources,
      thinking_ms: thinkingMs,
      created_at: time
    })
    if (role === 'assistant' && progress != null) {
      const n = Number(progress)
      session.progress = Number.isFinite(n) ? Math.max(0, Math.min(100, Math.round(n))) : 0
    }
    session.updated_at = time
    return id
  }
  const boardData = (boardId, forAi) => {
    const columns = sorted(data.columns, 'board_id', boardId).map((c) => ({ ...c }))
    const columnIds = new Set(columns.map((c) => c.id))
    const cards = [...data.cards.values()]
      .filter(
        (c) =>
          columnIds.has(c.column_id) &&
          active(c.note_id) &&
          (!forAi || isVisible(active(c.note_id)))
      )
      .sort((a, b) => a.position - b.position || a.id - b.id)
      .map((c) => ({ ...c, title: data.notes.get(c.note_id).title }))
    return { columns, cards }
  }

  const handle = (cmd, a = {}) => {
    switch (cmd) {
      case 'list_tree':
      case 'list_tree_for_ai':
        return [...data.notes.values()]
          .filter(
            (n) =>
              !n.deleted &&
              (cmd === 'list_tree' ||
                (!n.external_path && (!isVisible(n) ? false : true)))
          )
          .sort((x, y) => y.updated_at - x.updated_at)
          .map(meta)
      case 'get_note':
      case 'get_note_for_ai': {
        const note = active(a.id)
        if (!note) return null
        if (cmd === 'get_note_for_ai' && (note.external_path || !isVisible(note))) return null
        return noteOut(note)
      }
      case 'set_note_ai_visibility': {
        const note = active(a.id)
        if (!note) throw new Error('note not found')
        note.ai_visibility = a.visibility || 'inherit'
        note.updated_at = now()
        return null
      }
      case 'take_cli_open_file':
        return data.cliOpenFile || null
      case 'open_external_md': {
        let note = [...data.notes.values()].find((n) => n.external_path === a.path && !n.deleted)
        if (!note) {
          const title = String(a.path).split(/[\\/]/).pop().replace(/\.md$/i, '')
          note = data.notes.get(addNote({ title, content: data.externalContent, external_path: a.path }))
        }
        return noteOut(note)
      }
      case 'create_note':
        return addNote({ parent_id: a.parentId ?? null, title: a.title, content: a.content ?? '' })
      case 'create_board_note': {
        if (!data.columns.has(a.columnId)) throw new Error('column not found')
        const noteId = addNote({ title: '新任务', board_only: true })
        const cardId = nextId()
        data.cards.set(cardId, {
          id: cardId,
          column_id: a.columnId,
          note_id: noteId,
          position: sorted(data.cards, 'column_id', a.columnId).length
        })
        return noteId
      }
      case 'update_note': {
        const note = data.notes.get(a.id)
        if (note) {
          note.title = a.title
          note.content = a.content
          note.updated_at = now()
          links(note)
        }
        return null
      }
      case 'rename_note': {
        const note = data.notes.get(a.id)
        if (note) {
          note.title = a.title
          note.updated_at = now()
        }
        return null
      }
      case 'move_note': {
        const note = data.notes.get(a.id)
        if (!note) throw new Error('note not found')
        note.parent_id = a.parentId ?? null
        note.updated_at = now()
        return null
      }
      case 'delete_note':
        for (const id of subtree(a.id, true)) {
          const note = data.notes.get(id)
          note.deleted = true
          note.trash_root = a.id
          note.deletedSeq = data.deletedSeq++
        }
        return null
      case 'list_trash':
        return [...data.notes.values()]
          .filter((n) => n.deleted && n.id === n.trash_root)
          .sort((x, y) => y.deletedSeq - x.deletedSeq)
          .map(meta)
      case 'restore_note':
        for (const id of subtree(a.id, false)) {
          const note = data.notes.get(id)
          if (note.trash_root !== a.id) continue
          note.deleted = false
          note.trash_root = null
          if (
            note.parent_id != null &&
            !subtree(a.id, false).includes(note.parent_id) &&
            data.notes.get(note.parent_id)?.deleted
          ) {
            note.parent_id = null
          }
        }
        return null
      case 'delete_forever':
        for (const id of subtree(a.id, false)) data.notes.delete(id)
        promoteOrphans()
        return null
      case 'empty_trash':
        for (const note of [...data.notes.values()]) {
          if (note.deleted && note.id === note.trash_root) {
            for (const id of subtree(note.id, false)) data.notes.delete(id)
          }
        }
        promoteOrphans()
        return null
      case 'backlinks':
      case 'backlinks_for_ai':
        return [...data.notes.values()]
          .filter(
            (n) =>
              !n.deleted &&
              !n.external_path &&
              (n._links || []).includes(a.id) &&
              (cmd === 'backlinks' ||
                (isVisible(n) && isVisible(active(a.id) || { ai_visibility: 'inherit' })))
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
        const board = data.boards.get(a.id)
        if (board) board.name = a.name
        return null
      }
      case 'delete_board':
        for (const col of [...data.columns.values()]) {
          if (col.board_id !== a.id) continue
          for (const [cardId, card] of [...data.cards]) {
            if (card.column_id === col.id) data.cards.delete(cardId)
          }
          data.columns.delete(col.id)
        }
        data.boards.delete(a.id)
        promoteOrphans()
        return null
      case 'board_data':
      case 'board_data_for_ai':
        return boardData(a.boardId, cmd === 'board_data_for_ai')
      case 'create_column': {
        const id = nextId()
        data.columns.set(id, {
          id,
          board_id: a.boardId,
          name: a.name,
          position: sorted(data.columns, 'board_id', a.boardId).length
        })
        return id
      }
      case 'rename_column': {
        const col = data.columns.get(a.id)
        if (col) col.name = a.name
        return null
      }
      case 'delete_column':
        for (const [cardId, card] of [...data.cards]) {
          if (card.column_id === a.id) data.cards.delete(cardId)
        }
        data.columns.delete(a.id)
        promoteOrphans()
        return null
      case 'create_card': {
        const id = nextId()
        data.cards.set(id, {
          id,
          column_id: a.columnId,
          note_id: a.noteId,
          position: sorted(data.cards, 'column_id', a.columnId).length
        })
        return id
      }
      case 'move_card': {
        const card = data.cards.get(a.cardId)
        if (!card) throw new Error('card not found')
        if (!data.columns.has(a.columnId)) throw new Error('column not found')
        const oldColumn = card.column_id
        const ids = sorted(data.cards, 'column_id', a.columnId)
          .filter((c) => c.id !== card.id)
          .map((c) => c.id)
        let index = ids.length
        if (a.beforeCardId != null) {
          const pos = ids.indexOf(a.beforeCardId)
          if (pos >= 0) index = pos
        }
        ids.splice(index, 0, card.id)
        card.column_id = a.columnId
        ids.forEach((id, pos) => (data.cards.get(id).position = pos))
        if (oldColumn !== a.columnId) {
          sorted(data.cards, 'column_id', oldColumn).forEach((c, pos) => (c.position = pos))
        }
        return null
      }
      case 'delete_card':
        data.cards.delete(a.id)
        promoteOrphans()
        return null
      case 'graph_data': {
        const nodes = [...data.notes.values()]
          .filter((n) => !n.deleted)
          .map((n) => ({
            id: n.id,
            title: n.title,
            parent_id: n.parent_id,
            board_only: Boolean(n.board_only),
            created_at: n.created_at ?? n.updated_at ?? 0
          }))
        const edges = []
        for (const note of data.notes.values()) {
          if (note.deleted) continue
          for (const target of note._links || []) {
            const targetNote = data.notes.get(target)
            if (targetNote && !targetNote.deleted) edges.push({ source: note.id, target })
          }
        }
        return { nodes, links: edges }
      }
      case 'list_chat_sessions':
        return [...data.chatSessions.values()]
          .sort((x, y) => y.updated_at - x.updated_at || y.id - x.id)
          .map((s) => ({ ...s }))
      case 'create_chat_session': {
        const id = nextId()
        const time = now()
        data.chatSessions.set(id, { id, title: a.title, created_at: time, updated_at: time })
        return id
      }
      case 'rename_chat_session': {
        const session = data.chatSessions.get(a.id)
        if (session) session.title = a.title
        return null
      }
      case 'delete_chat_session':
        data.chatSessions.delete(a.id)
        data.chatMessages = data.chatMessages.filter((m) => m.session_id !== a.id)
        return null
      case 'list_chat_messages':
        return data.chatMessages
          .filter((m) => m.session_id === a.sessionId)
          .sort((x, y) => x.id - y.id)
          .map((m) => ({ ...m }))
      case 'truncate_chat_messages': {
        data.chatMessages = data.chatMessages.filter(
          (m) => !(m.session_id === a.sessionId && m.id >= a.fromMessageId)
        )
        const session = data.chatSessions.get(a.sessionId)
        if (session) {
          if (!data.chatMessages.some((m) => m.session_id === a.sessionId)) session.title = '新对话'
          session.updated_at = now()
        }
        return null
      }
      case 'add_chat_message':
        return chatMessage(a.sessionId, a.role, a.content, a.sources || [], a.thinkingMs || 0)
      case 'list_study_sessions':
        return [...data.studySessions.values()]
          .sort((x, y) => y.updated_at - x.updated_at || y.id - x.id)
          .map((s) => ({ ...s }))
      case 'create_study_session': {
        let root = a.rootNoteId
        if (root == null) root = addNote({ title: a.title })
        else if (!active(root)) throw new Error('note not found')
        const id = nextId()
        const time = now()
        data.studySessions.set(id, {
          id,
          title: a.title,
          goal: a.goal || '',
          root_note_id: root,
          web_search: Boolean(a.webSearch),
          progress: 0,
          created_at: time,
          updated_at: time
        })
        return id
      }
      case 'rename_study_session': {
        const session = data.studySessions.get(a.id)
        if (session) {
          session.title = a.title
          session.updated_at = now()
        }
        return null
      }
      case 'delete_study_session':
        data.studySessions.delete(a.id)
        data.studyMessages = data.studyMessages.filter((m) => m.session_id !== a.id)
        return null
      case 'set_study_root_note': {
        const session = data.studySessions.get(a.id)
        if (!session) throw new Error('session not found')
        if (!active(a.rootNoteId)) throw new Error('note not found')
        session.root_note_id = a.rootNoteId
        session.updated_at = now()
        return null
      }
      case 'list_study_messages':
        return data.studyMessages
          .filter((m) => m.session_id === a.sessionId)
          .sort((x, y) => x.id - y.id)
          .map((m) => ({ ...m }))
      case 'truncate_study_messages':
        data.studyMessages = data.studyMessages.filter(
          (m) => !(m.session_id === a.sessionId && m.id >= a.fromMessageId)
        )
        return null
      case 'add_study_message':
        return studyMessage(
          a.sessionId,
          a.role,
          a.content,
          a.sources || [],
          a.thinkingMs || 0,
          a.progress ?? null
        )
      case 'study_notes_context': {
        const root = active(a.rootNoteId)
        const rootHidden = Boolean(root && !isVisible(root))
        return {
          content: rootHidden ? '' : '笔记上下文',
          hidden_excluded: 0,
          root_hidden: rootHidden
        }
      }
      case 'search_notes':
      case 'search_notes_for_ai': {
        const query = (a.q || '').toLowerCase()
        return [...data.notes.values()]
          .filter(
            (n) =>
              !n.deleted &&
              (cmd === 'search_notes' || (!n.external_path && isVisible(n))) &&
              ((n.title || '').toLowerCase().includes(query) ||
                (n.content || '').toLowerCase().includes(query))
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
      case 'ai_chat': {
        const prompt = (a.messages || []).map((m) => m.content || '').join('\n')
        if (prompt.includes('文件名')) return 'Rust 学习笔记'
        if (prompt.includes('小标题')) return '测试对话标题'
        return 'AI 回复'
      }
      case 'ai_chat_tools':
        return { content: 'AI 回复', tool_calls: [] }
      case 'claim_mcp_write':
        return true
      case 'resolve_mcp_write':
        return null
      case 'set_mcp_write_enabled':
        return { enabled: true, write_enabled: Boolean(a.enabled), port: 1, token: 't', http_url: 'http://127.0.0.1:1/mcp', stdio_config: '{}' }
      default:
        throw new Error(`unexpected command: ${cmd}`)
    }
  }

  return {
    get data() {
      return data
    },
    handle,
    reset() {
      data = fresh()
    },
    seedNote(title, parentId = null, opts = {}) {
      return addNote({
        parent_id: parentId,
        title,
        content: opts.content || '',
        board_only: Boolean(opts.board_only),
        ai_visibility: opts.ai_visibility || 'inherit',
        external_path: opts.external_path || null
      })
    },
    seedBoard(name) {
      const id = nextId()
      data.boards.set(id, { id, name, position: data.boards.size })
      return id
    },
    seedColumn(boardId, name) {
      const id = nextId()
      data.columns.set(id, {
        id,
        board_id: boardId,
        name,
        position: sorted(data.columns, 'board_id', boardId).length
      })
      return id
    },
    seedCard(columnId, noteId) {
      const id = nextId()
      data.cards.set(id, {
        id,
        column_id: columnId,
        note_id: noteId,
        position: sorted(data.cards, 'column_id', columnId).length
      })
      return id
    }
  }
}

export const backend = createBackend()

globalThis.window = {
  __TAURI_INTERNALS__: {
    invoke: async (cmd, args = {}) => {
      invokeLog.push({ cmd, args })
      return backend.handle(cmd, args)
    }
  }
}

export async function resolveDialog(value) {
  assert.equal(dialog.open, true)
  const resolve = dialog.resolve
  dialog.open = false
  dialog.resolve = null
  resolve?.(value)
  await Promise.resolve()
}

export async function expectDialog(promise, title, value = true) {
  await tick()
  assert.equal(dialog.open, true, `expected dialog: ${title}`)
  if (title) assert.equal(dialog.title, title)
  await resolveDialog(value)
  return await promise
}

export async function withBackend(handlers, fn) {
  const original = backend.handle
  backend.handle = (cmd, args) => {
    const handler = handlers[cmd]
    return handler ? handler(args, original, cmd) : original(cmd, args)
  }
  try {
    return await fn()
  } finally {
    backend.handle = original
  }
}
