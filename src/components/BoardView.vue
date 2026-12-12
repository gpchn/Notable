<script setup>
import { onMounted, ref } from 'vue'
import {
  state,
  loadBoard,
  openNote,
  refreshTree,
  setBoardBatchMode,
  toggleCardSelected
} from '../store'
import * as api from '../lib/api'
import { confirmDialog, promptDialog } from '../dialog'
import LinkPicker from './LinkPicker.vue'
import Icon from './Icon.vue'

const pickingColumn = ref(null)

onMounted(async () => {
  if (!state.boardId && state.boards.length) state.boardId = state.boards[0].id
  if (state.boardId && !state.boardData) await loadBoard(state.boardId)
})

async function reload() {
  if (state.boardId) await loadBoard(state.boardId)
}

async function renameColumn(col) {
  const name = await promptDialog({
    title: '重命名列',
    value: col.name,
    placeholder: '列名称'
  })
  if (!name || name === col.name) return
  await api.renameColumn(col.id, name)
  await reload()
}

async function removeColumn(id) {
  const ok = await confirmDialog({
    title: '删除列',
    message: '列里的卡片会移除，笔记本身不删除。',
    confirmText: '删除',
    danger: true
  })
  if (!ok) return
  await api.deleteColumn(id)
  await reload()
  await refreshTree()
}

function cardsOf(colId) {
  return (state.boardData?.cards || []).filter((c) => c.column_id === colId)
}

function dragStart(e, cardId) {
  if (state.boardBatchMode) return
  e.dataTransfer.setData('text/x-notable-card', String(cardId))
  e.dataTransfer.effectAllowed = 'move'
}

function onCardClick(card) {
  if (state.boardBatchMode) toggleCardSelected(card.id)
  else openNote(card.note_id, true)
}

async function createCardNote(colId) {
  const id = await api.createBoardNote(colId)
  await reload()
  await refreshTree()
  await openNote(id, true)
}

async function dropOnColumn(e, colId) {
  const id = Number(e.dataTransfer.getData('text/x-notable-card'))
  if (!id) return
  await api.moveCard(id, colId, null)
  await reload()
}

async function dropOnCard(e, card) {
  const id = Number(e.dataTransfer.getData('text/x-notable-card'))
  if (!id || id === card.id) return
  await api.moveCard(id, card.column_id, card.id)
  await reload()
}

function addCard(colId) {
  pickingColumn.value = colId
}

async function pickCard(note) {
  if (pickingColumn.value == null) return
  await api.createCard(pickingColumn.value, note.id)
  pickingColumn.value = null
  await reload()
}

async function removeCard(id) {
  await api.deleteCard(id)
  await reload()
  await refreshTree()
}
</script>

<template>
  <div class="board-view">
    <div class="columns" v-if="state.boardData">
      <div
        class="column"
        v-for="col in state.boardData.columns"
        :key="col.id"
        @dragover.prevent
        @drop.prevent="dropOnColumn($event, col.id)"
      >
        <div class="column-head">
          <span class="col-title">
            {{ col.name }}
            <span class="col-count">{{ cardsOf(col.id).length }}</span>
          </span>
          <span v-if="!state.boardBatchMode" class="col-actions">
            <button title="新建笔记" aria-label="新建笔记" @click="createCardNote(col.id)">
              <Icon name="plus" :size="14" />
            </button>
            <button title="添加已有笔记" aria-label="添加已有笔记" @click="addCard(col.id)">
              <Icon name="link" :size="14" />
            </button>
            <button title="重命名列" aria-label="重命名列" @click="renameColumn(col)">
              <Icon name="edit" :size="14" />
            </button>
            <button title="删除列" aria-label="删除列" @click="removeColumn(col.id)">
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
      <p>还没有看板。先在左侧新建一个看板。</p>
    </div>

    <LinkPicker v-if="pickingColumn" @close="pickingColumn = null" @pick="pickCard" />
  </div>
</template>
