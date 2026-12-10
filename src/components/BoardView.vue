<script setup>
import { onMounted, ref } from 'vue'
import { state, loadBoard, openNote } from '../store'
import * as api from '../lib/api'
import { confirmDialog } from '../dialog'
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
}

function cardsOf(colId) {
  return (state.boardData?.cards || []).filter((c) => c.column_id === colId)
}

function dragStart(e, cardId) {
  e.dataTransfer.setData('text/x-notable-card', String(cardId))
  e.dataTransfer.effectAllowed = 'move'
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
          <span class="col-actions">
            <button title="添加卡片" aria-label="添加卡片" @click="addCard(col.id)">
              <Icon name="plus" :size="14" />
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
            draggable="true"
            @dragstart="dragStart($event, card.id)"
            @dragover.prevent
            @drop.stop.prevent="dropOnCard($event, card)"
            @click="openNote(card.note_id)"
          >
            <span class="card-title">{{ card.title || '未命名笔记' }}</span>
            <button class="card-del" aria-label="移除卡片" @click.stop="removeCard(card.id)">
              <Icon name="trash" :size="13" />
            </button>
          </div>
        </div>
      </div>
    </div>

    <LinkPicker v-if="pickingColumn" @close="pickingColumn = null" @pick="pickCard" />
  </div>
</template>
