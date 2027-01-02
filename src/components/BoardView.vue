<script setup>
import { onBeforeUnmount, onMounted, reactive, watch } from 'vue'
import {
  state,
  loadBoard,
  openNote,
  refreshTree,
  toggleCardSelected,
  createBoardNote,
  removeBoardColumn,
  startColumnRename,
  commitColumnRename,
  cancelColumnRename
} from '../store.js'
import * as api from '../lib/api.js'
import { alertDialog } from '../dialog.js'
import Icon from './Icon.vue'

const emit = defineEmits(['column-context'])
const preview = reactive({ open: false, x: 0, y: 0, title: '', content: '', empty: false })
let previewTimer = null
let hoveredCardId = null

function hidePreview() {
  clearTimeout(previewTimer)
  preview.open = false
  hoveredCardId = null
}

function onCardEnter(card, e) {
  if (state.boardBatchMode) return
  clearTimeout(previewTimer)
  preview.open = false
  hoveredCardId = card.id
  const el = e.currentTarget
  previewTimer = setTimeout(async () => {
    try {
      const note = await api.getNote(card.note_id)
      if (!note || hoveredCardId !== card.id) return
      const rect = el.getBoundingClientRect()
      const width = 360
      const height = 260
      let x = rect.right + 8
      if (x + width > window.innerWidth - 12) x = rect.left - width - 8
      x = Math.max(12, Math.min(x, window.innerWidth - width - 12))
      let y = rect.bottom + 8
      if (y + height > window.innerHeight - 12) y = rect.top - height - 8
      y = Math.max(12, y)
      const content = note.content || ''
      preview.title = note.title || card.title || '未命名笔记'
      preview.content = content.length > 600 ? `${content.slice(0, 600)}…` : content
      preview.empty = !content.trim()
      preview.x = x
      preview.y = y
      preview.open = true
    } catch {}
  }, 350)
}

onMounted(async () => {
  window.addEventListener('resize', hidePreview)
  if (!state.boardId && state.boards.length) state.boardId = state.boards[0].id
  if (state.boardId && !state.boardData) await loadBoard(state.boardId)
})

onBeforeUnmount(() => {
  hidePreview()
  window.removeEventListener('resize', hidePreview)
})

watch(() => state.boardId, hidePreview)

watch(
  () => state.boardBatchMode,
  (on) => {
    if (on) hidePreview()
  }
)

const reload = async () => {
  if (state.boardId) await loadBoard(state.boardId)
}
const cardsOf = (colId) => (state.boardData?.cards || []).filter((c) => c.column_id === colId)

function onColumnKey(e, col) {
  if (e.key !== 'F2' || state.boardBatchMode) return
  e.preventDefault()
  startColumnRename(col, 'main')
}

function onColumnRenameEnter(e, col) {
  if (e.isComposing || e.keyCode === 229) return
  e.preventDefault()
  commitColumnRename(col)
}

function dragStart(e, cardId) {
  hidePreview()
  if (state.boardBatchMode) return
  e.dataTransfer.setData('text/x-notable-card', String(cardId))
  e.dataTransfer.effectAllowed = 'move'
}

function onCardClick(card) {
  hidePreview()
  if (state.boardBatchMode) toggleCardSelected(card.id)
  else openNote(card.note_id, true)
}

async function dropOnColumn(e, colId) {
  const id = Number(e.dataTransfer.getData('text/x-notable-card'))
  if (!id) return
  try {
    await api.moveCard(id, colId, null)
  } catch (err) {
    await alertDialog({ title: '移动卡片失败', message: String(err) })
    return
  }
  await reload()
}

async function dropOnCard(e, card) {
  const id = Number(e.dataTransfer.getData('text/x-notable-card'))
  if (!id || id === card.id) return
  try {
    await api.moveCard(id, card.column_id, card.id)
  } catch (err) {
    await alertDialog({ title: '移动卡片失败', message: String(err) })
    return
  }
  await reload()
}

async function removeCard(id) {
  hidePreview()
  try {
    await api.deleteCard(id)
  } catch (err) {
    await alertDialog({ title: '移除卡片失败', message: String(err) })
    return
  }
  await reload()
  await refreshTree()
}
</script>

<template>
  <div class="board-view" data-guide="board-view">
    <div class="columns" v-if="state.boardData" @scroll.passive="hidePreview">
      <div
        class="column"
        v-for="col in state.boardData.columns"
        :key="col.id"
        :data-column-id="col.id"
        @dragover.prevent
        @drop.prevent="dropOnColumn($event, col.id)"
      >
        <div
          class="column-head"
          data-guide-avoid
          tabindex="0"
          @keydown="onColumnKey($event, col)"
          @contextmenu.prevent="emit('column-context', col, $event)"
        >
          <span class="col-title">
            <input
              v-if="state.renamingColumnId === col.id && state.renamingColumnSurface === 'main'"
              class="col-rename"
              autocomplete="off"
              :value="state.renameColumnDraft"
              @input="state.renameColumnDraft = $event.target.value"
              @keydown.stop
              @keydown.enter="onColumnRenameEnter($event, col)"
              @keydown.esc.prevent="cancelColumnRename"
              @blur="commitColumnRename(col)"
              @click.stop
            />
            <span v-else class="col-name">{{ col.name }}</span>
            <span class="col-count">{{ cardsOf(col.id).length }}</span>
          </span>
          <span v-if="!state.boardBatchMode" class="col-actions">
            <button title="新建笔记" aria-label="新建笔记" @click="createBoardNote(col.id)">
              <Icon name="plus" :size="14" />
            </button>
            <button title="重命名列" aria-label="重命名列" @click="startColumnRename(col, 'main')">
              <Icon name="edit" :size="14" />
            </button>
            <button title="删除列" aria-label="删除列" @click="removeBoardColumn(col.id)">
              <Icon name="trash" :size="14" />
            </button>
          </span>
        </div>
        <div class="cards">
          <div
            class="card"
            v-for="card in cardsOf(col.id)"
            :key="card.id"
            :class="{
              selected: state.boardBatchMode && state.selectedCardIds.includes(card.id),
              batch: state.boardBatchMode
            }"
            :draggable="!state.boardBatchMode"
            @dragstart="dragStart($event, card.id)"
            @dragover.prevent
            @drop.stop.prevent="dropOnCard($event, card)"
            @mouseenter="onCardEnter(card, $event)"
            @mouseleave="hidePreview"
            @click="onCardClick(card)"
          >
            <span
              v-if="state.boardBatchMode"
              class="card-check"
              :class="{ on: state.selectedCardIds.includes(card.id) }"
              aria-hidden="true"
            >
              <Icon v-if="state.selectedCardIds.includes(card.id)" name="check" :size="12" />
            </span>
            <span class="card-title">{{ card.title || '未命名笔记' }}</span>
            <button
              v-if="!state.boardBatchMode"
              class="card-del"
              aria-label="移除卡片"
              @click.stop="removeCard(card.id)"
            >
              <Icon name="trash" :size="13" />
            </button>
          </div>
        </div>
      </div>
    </div>
    <div v-else class="empty">
      <div class="empty-icon"><Icon name="board" :size="26" /></div>
      <p data-guide-avoid>还没有看板。先在左侧新建一个看板。</p>
    </div>
    <Teleport to="body">
      <div
        v-if="preview.open"
        class="card-preview"
        :style="{ left: preview.x + 'px', top: preview.y + 'px' }"
      >
        <div class="card-preview-title">{{ preview.title }}</div>
        <div v-if="preview.empty" class="card-preview-empty">空笔记</div>
        <div v-else class="card-preview-body">{{ preview.content }}</div>
      </div>
    </Teleport>
  </div>
</template>
