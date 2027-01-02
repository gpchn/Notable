import test from 'node:test'
import assert from 'node:assert/strict'
import * as api from './api.js'

let calls = []
const payload = { ok: true }
globalThis.window = {
  __TAURI_INTERNALS__: {
    invoke: async (cmd, args) => {
      calls.push({ cmd, args })
      return payload
    }
  }
}

test.beforeEach(() => {
  calls = []
})

const cases = [
  [() => api.listTree(), 'list_tree', {}],
  [() => api.getNote(3), 'get_note', { id: 3 }],
  [() => api.createNote(1, '标题'), 'create_note', { parentId: 1, title: '标题', content: '' }],
  [
    () => api.createNote(null, '根', '正文'),
    'create_note',
    { parentId: null, title: '根', content: '正文' }
  ],
  [() => api.createBoardNote(7), 'create_board_note', { columnId: 7 }],
  [() => api.updateNote(2, 't', 'c'), 'update_note', { id: 2, title: 't', content: 'c' }],
  [() => api.renameNote(2, 't'), 'rename_note', { id: 2, title: 't' }],
  [() => api.moveNote(2, 5), 'move_note', { id: 2, parentId: 5 }],
  [() => api.moveNote(2, null), 'move_note', { id: 2, parentId: null }],
  [() => api.deleteNote(2), 'delete_note', { id: 2 }],
  [() => api.listTrash(), 'list_trash', {}],
  [() => api.restoreNote(2), 'restore_note', { id: 2 }],
  [() => api.deleteForever(2), 'delete_forever', { id: 2 }],
  [() => api.emptyTrash(), 'empty_trash', {}],
  [() => api.searchNotes('q'), 'search_notes', { q: 'q' }],
  [() => api.retrieveNotes(['a', 'b']), 'retrieve_notes', { terms: ['a', 'b'] }],
  [() => api.backlinks(4), 'backlinks', { id: 4 }],
  [() => api.listBoards(), 'list_boards', {}],
  [() => api.createBoard('B'), 'create_board', { name: 'B' }],
  [() => api.renameBoard(1, 'B2'), 'rename_board', { id: 1, name: 'B2' }],
  [() => api.deleteBoard(1), 'delete_board', { id: 1 }],
  [() => api.boardData(9), 'board_data', { boardId: 9 }],
  [() => api.createColumn(9, 'C'), 'create_column', { boardId: 9, name: 'C' }],
  [() => api.renameColumn(4, 'C2'), 'rename_column', { id: 4, name: 'C2' }],
  [() => api.deleteColumn(4), 'delete_column', { id: 4 }],
  [() => api.createCard(4, 8), 'create_card', { columnId: 4, noteId: 8 }],
  [() => api.moveCard(6, 4), 'move_card', { cardId: 6, columnId: 4, beforeCardId: null }],
  [() => api.moveCard(6, 4, 9), 'move_card', { cardId: 6, columnId: 4, beforeCardId: 9 }],
  [() => api.deleteCard(6), 'delete_card', { id: 6 }],
  [() => api.getAiConfig(), 'get_ai_config', {}],
  [
    () => api.saveAiConfig('deepseek', 'u', 'm'),
    'save_ai_config',
    { provider: 'deepseek', baseUrl: 'u', model: 'm' }
  ],
  [() => api.saveApiKey('deepseek', 'k'), 'save_api_key', { provider: 'deepseek', key: 'k' }],
  [() => api.getSearchConfig(), 'get_search_config', {}],
  [() => api.saveSearchConfig('tavily', ''), 'save_search_config', { provider: 'tavily', baseUrl: '' }],
  [() => api.saveSearchConfig('searxng', 'https://s.example'), 'save_search_config', { provider: 'searxng', baseUrl: 'https://s.example' }],
  [() => api.saveSearchApiKey('tavily', 'k'), 'save_search_api_key', { provider: 'tavily', key: 'k' }],
  [() => api.getDataLocation(), 'get_data_location', {}],
  [() => api.setDataLocation('install'), 'set_data_location', { location: 'install' }],
  [() => api.unlockDatabase('abc'), 'unlock_database', { key: 'abc' }],
  [() => api.getDatabaseRecoveryKey(), 'get_database_recovery_key', {}],
  [() => api.cloudStatus(), 'cloud_status', {}],
  [
    () => api.cloudRegister('https://s', 'a@b.c', 'pw'),
    'cloud_register',
    { serverUrl: 'https://s', email: 'a@b.c', password: 'pw', code: '' }
  ],
  [
    () => api.cloudRegister('https://s', 'a@b.c', 'pw', '123456'),
    'cloud_register',
    { serverUrl: 'https://s', email: 'a@b.c', password: 'pw', code: '123456' }
  ],
  [
    () => api.cloudLogin('https://s', 'a@b.c', 'pw'),
    'cloud_login',
    { serverUrl: 'https://s', email: 'a@b.c', password: 'pw' }
  ],
  [() => api.cloudLogout(), 'cloud_logout', {}],
  [() => api.cloudGetToken(), 'cloud_get_token', {}],
  [() => api.cloudGetBackupKey(), 'cloud_get_backup_key', {}],
  [() => api.cloudImportBackupKey('k'), 'cloud_import_backup_key', { key: 'k' }],
  [() => api.cloudListSnapshots(), 'cloud_list_snapshots', {}],
  [() => api.cloudDeleteSnapshot('id1'), 'cloud_delete_snapshot', { id: 'id1' }],
  [() => api.cloudSync(), 'cloud_sync', { force: false }],
  [() => api.cloudSync(true), 'cloud_sync', { force: true }],
  [() => api.getAiQuota('deepseek'), 'get_ai_quota', { provider: 'deepseek', force: false }],
  [() => api.getAiQuota('deepseek', true), 'get_ai_quota', { provider: 'deepseek', force: true }],
  [() => api.pickOpenPath({ title: 't' }), 'plugin:dialog|open', { options: { title: 't' } }],
  [
    () => api.exportMarkdown('dir'),
    'export_markdown',
    { destination: 'dir', excludePrivate: false }
  ],
  [
    () => api.exportMarkdown('dir', true),
    'export_markdown',
    { destination: 'dir', excludePrivate: true }
  ],
  [() => api.importMarkdown(['a.md']), 'import_markdown', { paths: ['a.md'] }],
  [
    () => api.aiChat([{ role: 'user', content: 'hi' }]),
    'ai_chat',
    { messages: [{ role: 'user', content: 'hi' }] }
  ],
  [
    () => api.aiChatTools([{ role: 'user', content: 'hi' }], []),
    'ai_chat_tools',
    { messages: [{ role: 'user', content: 'hi' }], tools: [] }
  ],
  [() => api.setMcpWriteEnabled(true), 'set_mcp_write_enabled', { enabled: true }],
  [() => api.openExternal('https://example.com'), 'open_external', { url: 'https://example.com' }],
  [() => api.openDataDir(), 'open_data_dir', {}],
  [() => api.setNoteAiVisibility(2, 'private'), 'set_note_ai_visibility', { id: 2, visibility: 'private' }],
  [() => api.takeCliOpenFile(), 'take_cli_open_file', {}],
  [() => api.openExternalMd('C:/tmp/a.md'), 'open_external_md', { path: 'C:/tmp/a.md' }],
  [() => api.graphData(), 'graph_data', {}],
  [() => api.listChatSessions(), 'list_chat_sessions', {}],
  [() => api.createChatSession('新对话'), 'create_chat_session', { title: '新对话' }],
  [() => api.renameChatSession(1, '标题'), 'rename_chat_session', { id: 1, title: '标题' }],
  [() => api.deleteChatSession(1), 'delete_chat_session', { id: 1 }],
  [() => api.listChatMessages(2), 'list_chat_messages', { sessionId: 2 }],
  [
    () => api.addChatMessage(2, 'user', 'hi'),
    'add_chat_message',
    { sessionId: 2, role: 'user', content: 'hi', sources: [], thinkingMs: 0 }
  ],
  [
    () => api.truncateChatMessages(2, 9),
    'truncate_chat_messages',
    { sessionId: 2, fromMessageId: 9 }
  ],
  [() => api.listStudySessions(), 'list_study_sessions', {}],
  [
    () => api.createStudySession('主题', '目标', null, true),
    'create_study_session',
    { title: '主题', goal: '目标', rootNoteId: null, webSearch: true }
  ],
  [
    () => api.createStudySession('主题', '', 5, false),
    'create_study_session',
    { title: '主题', goal: '', rootNoteId: 5, webSearch: false }
  ],
  [() => api.renameStudySession(1, '新'), 'rename_study_session', { id: 1, title: '新' }],
  [() => api.deleteStudySession(1), 'delete_study_session', { id: 1 }],
  [() => api.setStudyRootNote(1, 5), 'set_study_root_note', { id: 1, rootNoteId: 5 }],
  [() => api.listStudyMessages(2), 'list_study_messages', { sessionId: 2 }],
  [
    () => api.addStudyMessage(2, 'assistant', 'answer', [{ title: 't', url: 'u' }]),
    'add_study_message',
    { sessionId: 2, role: 'assistant', content: 'answer', sources: [{ title: 't', url: 'u' }], thinkingMs: 0, progress: null }
  ],
  [
    () => api.truncateStudyMessages(2, 9),
    'truncate_study_messages',
    { sessionId: 2, fromMessageId: 9 }
  ],
  [() => api.studyNotesContext(5), 'study_notes_context', { rootNoteId: 5 }],
  [() => api.webSearch('rust'), 'web_search', { query: 'rust' }],
  [() => api.imageSearch('故宫 太和殿'), 'image_search', { query: '故宫 太和殿' }]
]

test('streaming AI wrappers listen for matching deltas and pass streamId', async () => {
  const callbacks = new Map()
  let callbackId = 0
  let listenHandler = null
  let seenStreamArgs = null
  const originalInvoke = window.__TAURI_INTERNALS__.invoke
  window.__TAURI_INTERNALS__.transformCallback = (handler) => {
    const id = ++callbackId
    callbacks.set(id, handler)
    return id
  }
  window.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener: () => {} }
  window.__TAURI_INTERNALS__.invoke = async (cmd, args) => {
    if (cmd === 'plugin:event|listen') {
      listenHandler = callbacks.get(args.handler)
      return 7
    }
    if (cmd === 'plugin:event|unlisten') return null
    if (cmd === 'ai_chat') {
      seenStreamArgs = args
      listenHandler?.({ event: 'ai-stream', id: 1, payload: { id: 'other', delta: '忽略' } })
      listenHandler?.({
        event: 'ai-stream',
        id: 2,
        payload: { id: args.streamId, delta: '流式' }
      })
      listenHandler?.({
        event: 'ai-stream',
        id: 3,
        payload: { id: args.streamId, reasoning: '思考' }
      })
      return '流式回复'
    }
    throw new Error(`unexpected ${cmd}`)
  }
  try {
    let deltas = ''
    let reasoning = ''
    const result = await api.aiChat(
      [{ role: 'user', content: 'hi' }],
      (delta) => {
        deltas += delta
      },
      (delta) => {
        reasoning += delta
      }
    )
    assert.equal(result, '流式回复')
    assert.equal(deltas, '流式')
    assert.equal(reasoning, '思考')
    assert.ok(seenStreamArgs.streamId)
    assert.deepEqual(seenStreamArgs.messages, [{ role: 'user', content: 'hi' }])
  } finally {
    window.__TAURI_INTERNALS__.invoke = originalInvoke
    delete window.__TAURI_INTERNALS__.transformCallback
    delete window.__TAURI_EVENT_PLUGIN_INTERNALS__
  }
})

test('api wrappers invoke the exact Tauri command and arguments', async () => {
  for (const [call, cmd, args] of cases) {
    calls = []
    const result = await call()
    assert.equal(result, payload)
    assert.equal(calls.length, 1)
    assert.equal(calls[0].cmd, cmd)
    assert.deepEqual(calls[0].args, args)
  }
})
