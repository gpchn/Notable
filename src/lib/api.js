import { invoke } from '@tauri-apps/api/core'

export const listTree = () => invoke('list_tree')
export const getNote = (id) => invoke('get_note', { id })
export const createNote = (parentId, title, content = '') =>
  invoke('create_note', { parentId: parentId ?? null, title, content })
export const updateNote = (id, title, content) =>
  invoke('update_note', { id, title, content })
export const moveNote = (id, parentId) => invoke('move_note', { id, parentId: parentId ?? null })
export const deleteNote = (id) => invoke('delete_note', { id })
export const listTrash = () => invoke('list_trash')
export const restoreNote = (id) => invoke('restore_note', { id })
export const deleteForever = (id) => invoke('delete_forever', { id })
export const emptyTrash = () => invoke('empty_trash')
export const searchNotes = (q) => invoke('search_notes', { q })
export const backlinks = (id) => invoke('backlinks', { id })
export const listBoards = () => invoke('list_boards')
export const createBoard = (name) => invoke('create_board', { name })
export const boardData = (boardId) => invoke('board_data', { boardId })
export const createColumn = (boardId, name) => invoke('create_column', { boardId, name })
export const deleteColumn = (id) => invoke('delete_column', { id })
export const createCard = (columnId, noteId) => invoke('create_card', { columnId, noteId })
export const moveCard = (cardId, columnId, beforeCardId = null) =>
  invoke('move_card', { cardId, columnId, beforeCardId })
export const deleteCard = (id) => invoke('delete_card', { id })
export const getAiConfig = () => invoke('get_ai_config')
export const saveAiConfig = (baseUrl, model) => invoke('save_ai_config', { baseUrl, model })
export const saveApiKey = (key) => invoke('save_api_key', { key })
export const aiChat = (messages) => invoke('ai_chat', { messages })
