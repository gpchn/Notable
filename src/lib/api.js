import { invoke } from '@tauri-apps/api/core'
import { listen } from '@tauri-apps/api/event'

let aiStreamSeq = 0
let contentMutationListener = null

export function setContentMutationListener(listener) {
  contentMutationListener = listener
}

async function invokeMutation(cmd, payload) {
  const result = await invoke(cmd, payload)
  try {
    contentMutationListener?.()
  } catch {}
  return result
}

const canStream = () =>
  typeof window !== 'undefined' &&
  typeof window.__TAURI_INTERNALS__?.transformCallback === 'function'

async function invokeStreaming(cmd, payload, onDelta, onReasoning) {
  if ((!onDelta && !onReasoning) || !canStream()) return invoke(cmd, payload)
  const streamId = `ai-${Date.now()}-${++aiStreamSeq}`
  let unlisten = null
  try {
    unlisten = await listen('ai-stream', (event) => {
      const data = event?.payload
      if (data?.id !== streamId) return
      if (data.delta) onDelta?.(data.delta)
      if (data.reasoning) onReasoning?.(data.reasoning)
    })
  } catch {
    return invoke(cmd, payload)
  }
  try {
    return await invoke(cmd, { ...payload, streamId })
  } finally {
    unlisten?.()
  }
}

export const listTree = () => invoke('list_tree')
export const listTreeForAi = () => invoke('list_tree_for_ai')
export const getNote = (id) => invoke('get_note', { id })
export const getNoteForAi = (id) => invoke('get_note_for_ai', { id })
export const setNoteAiVisibility = (id, visibility) =>
  invokeMutation('set_note_ai_visibility', { id, visibility })
export const createNote = (parentId, title, content = '') =>
  invokeMutation('create_note', { parentId: parentId ?? null, title, content })
export const createBoardNote = (columnId) => invokeMutation('create_board_note', { columnId })
export const updateNote = (id, title, content) =>
  invokeMutation('update_note', { id, title, content })
export const renameNote = (id, title) => invokeMutation('rename_note', { id, title })
export const moveNote = (id, parentId) =>
  invokeMutation('move_note', { id, parentId: parentId ?? null })
export const deleteNote = (id) => invokeMutation('delete_note', { id })
export const listTrash = () => invoke('list_trash')
export const restoreNote = (id) => invokeMutation('restore_note', { id })
export const deleteForever = (id) => invokeMutation('delete_forever', { id })
export const emptyTrash = () => invokeMutation('empty_trash')
export const searchNotes = (q) => invoke('search_notes', { q })
export const searchNotesForAi = (q) => invoke('search_notes_for_ai', { q })
export const retrieveNotes = (terms) => invoke('retrieve_notes', { terms })
export const retrieveNotesForAi = (terms) => invoke('retrieve_notes_for_ai', { terms })
export const backlinks = (id) => invoke('backlinks', { id })
export const backlinksForAi = (id) => invoke('backlinks_for_ai', { id })
export const listBoards = () => invoke('list_boards')
export const createBoard = (name) => invokeMutation('create_board', { name })
export const renameBoard = (id, name) => invokeMutation('rename_board', { id, name })
export const deleteBoard = (id) => invokeMutation('delete_board', { id })
export const boardData = (boardId) => invoke('board_data', { boardId })
export const boardDataForAi = (boardId) => invoke('board_data_for_ai', { boardId })
export const createColumn = (boardId, name) => invokeMutation('create_column', { boardId, name })
export const renameColumn = (id, name) => invokeMutation('rename_column', { id, name })
export const deleteColumn = (id) => invokeMutation('delete_column', { id })
export const createCard = (columnId, noteId) => invokeMutation('create_card', { columnId, noteId })
export const moveCard = (cardId, columnId, beforeCardId = null) =>
  invokeMutation('move_card', { cardId, columnId, beforeCardId })
export const deleteCard = (id) => invokeMutation('delete_card', { id })
export const getAiConfig = () => invoke('get_ai_config')
export const saveAiConfig = (provider, baseUrl, model) =>
  invoke('save_ai_config', { provider, baseUrl, model })
export const saveApiKey = (provider, key) => invoke('save_api_key', { provider, key })
export const getSearchConfig = () => invoke('get_search_config')
export const saveSearchConfig = (provider, baseUrl = '') =>
  invoke('save_search_config', { provider, baseUrl })
export const saveSearchApiKey = (provider, key) =>
  invoke('save_search_api_key', { provider, key })
export const getDataLocation = () => invoke('get_data_location')
export const setDataLocation = (location) => invoke('set_data_location', { location })
export const unlockDatabase = (key) => invoke('unlock_database', { key })
export const getDatabaseRecoveryKey = () => invoke('get_database_recovery_key')
export const cloudStatus = () => invoke('cloud_status')
export const cloudRegister = (serverUrl, email, password, code = '') =>
  invoke('cloud_register', { serverUrl, email, password, code })
export const cloudLogin = (serverUrl, email, password) =>
  invoke('cloud_login', { serverUrl, email, password })
export const cloudLogout = () => invoke('cloud_logout')
export const cloudGetToken = () => invoke('cloud_get_token')
export const cloudGetBackupKey = () => invoke('cloud_get_backup_key')
export const cloudImportBackupKey = (key) => invoke('cloud_import_backup_key', { key })
export const cloudListSnapshots = () => invoke('cloud_list_snapshots')
export const cloudDeleteSnapshot = (id) => invoke('cloud_delete_snapshot', { id })
export const cloudSync = (force = false) => invoke('cloud_sync', { force })
export const getAiQuota = (provider, force = false) => invoke('get_ai_quota', { provider, force })
export const pickOpenPath = (options) => invoke('plugin:dialog|open', { options })
export const exportMarkdown = (destination, excludePrivate = false) =>
  invoke('export_markdown', { destination, excludePrivate })
export const previewImportPackage = (source) => invoke('preview_import_package', { source })
export const applyImportPackage = (source, resolutions = {}) =>
  invokeMutation('apply_import_package', { source, resolutions })
export const importMarkdown = (paths) => invokeMutation('import_markdown', { paths })
export const aiChat = (messages, onDelta, onReasoning) =>
  invokeStreaming('ai_chat', { messages }, onDelta, onReasoning)
export const aiChatTools = (messages, tools = [], onDelta, onReasoning) =>
  invokeStreaming('ai_chat_tools', { messages, tools }, onDelta, onReasoning)
export const openExternal = (url) => invoke('open_external', { url })
export const openDataDir = () => invoke('open_data_dir')
export const takeCliOpenFile = () => invoke('take_cli_open_file')
export const openExternalMd = (path) => invoke('open_external_md', { path })
export const getMcpConfig = () => invoke('get_mcp_config')
export const setMcpEnabled = (enabled) => invoke('set_mcp_enabled', { enabled })
export const setMcpWriteEnabled = (enabled) => invoke('set_mcp_write_enabled', { enabled })
export const regenerateMcpToken = () => invoke('regenerate_mcp_token')
export const claimMcpWrite = (requestId) => invoke('claim_mcp_write', { requestId })
export const resolveMcpWrite = (requestId, result) =>
  invoke('resolve_mcp_write', { requestId, result })

export const graphData = () => invoke('graph_data')
export const graphDataForAi = () => invoke('graph_data_for_ai')
export const listChatSessions = () => invoke('list_chat_sessions')
export const createChatSession = (title) => invoke('create_chat_session', { title })
export const renameChatSession = (id, title) => invoke('rename_chat_session', { id, title })
export const deleteChatSession = (id) => invoke('delete_chat_session', { id })
export const listChatMessages = (sessionId) => invoke('list_chat_messages', { sessionId })
export const addChatMessage = (sessionId, role, content, sources = [], thinkingMs = 0) =>
  invoke('add_chat_message', { sessionId, role, content, sources, thinkingMs })
export const truncateChatMessages = (sessionId, fromMessageId) =>
  invoke('truncate_chat_messages', { sessionId, fromMessageId })

export const listStudySessions = () => invoke('list_study_sessions')
export const createStudySession = (title, goal, rootNoteId, webSearch) =>
  invoke('create_study_session', {
    title,
    goal,
    rootNoteId: rootNoteId ?? null,
    webSearch
  })
export const renameStudySession = (id, title) => invoke('rename_study_session', { id, title })
export const deleteStudySession = (id) => invoke('delete_study_session', { id })
export const setStudyRootNote = (id, rootNoteId) =>
  invoke('set_study_root_note', { id, rootNoteId })
export const listStudyMessages = (sessionId) => invoke('list_study_messages', { sessionId })
export const addStudyMessage = (
  sessionId,
  role,
  content,
  sources = [],
  thinkingMs = 0,
  progress = null
) =>
  invoke('add_study_message', {
    sessionId,
    role,
    content,
    sources,
    thinkingMs,
    progress
  })
export const truncateStudyMessages = (sessionId, fromMessageId) =>
  invoke('truncate_study_messages', { sessionId, fromMessageId })
export const studyNotesContext = (rootNoteId) =>
  invoke('study_notes_context', { rootNoteId })
export const webSearch = (query) => invoke('web_search', { query })
export const imageSearch = (query) => invoke('image_search', { query })
