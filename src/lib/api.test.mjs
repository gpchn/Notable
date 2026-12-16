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
  [() => api.saveAiConfig('u', 'm'), 'save_ai_config', { baseUrl: 'u', model: 'm' }],
  [() => api.saveApiKey('k'), 'save_api_key', { key: 'k' }],
  [
    () => api.aiChat([{ role: 'user', content: 'hi' }]),
    'ai_chat',
    { messages: [{ role: 'user', content: 'hi' }] }
  ],
  [() => api.openExternal('https://example.com'), 'open_external', { url: 'https://example.com' }],
  [() => api.openDataDir(), 'open_data_dir', {}]
]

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
