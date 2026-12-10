<script setup>
import { nextTick, ref, watch } from 'vue'
import { state, renameNote } from '../store'
import Icon from './Icon.vue'

const props = defineProps({
  node: { type: Object, required: true },
  level: { type: Number, default: 0 }
})
const emit = defineEmits(['select', 'add-child', 'remove', 'move', 'context', 'rename'])

const inputEl = ref(null)

watch(
  () => state.renamingId,
  async (id) => {
    if (id !== props.node.id) return
    await nextTick()
    inputEl.value?.focus()
    inputEl.value?.select()
  }
)

function toggle() {
  state.expanded[props.node.id] = !state.expanded[props.node.id]
}
function onDragStart(e) {
  e.dataTransfer.setData('text/x-notable-note', String(props.node.id))
  e.dataTransfer.effectAllowed = 'move'
}
function onDrop(e) {
  e.stopPropagation()
  const id = Number(e.dataTransfer.getData('text/x-notable-note'))
  if (id && id !== props.node.id) emit('move', id, props.node.id)
}
function onRowKey(e) {
  if (e.key === 'F2') {
    e.preventDefault()
    emit('rename', props.node.id)
  }
}
async function commitRename() {
  if (state.renamingId !== props.node.id) return
  const title = state.renameDraft.trim()
  state.renamingId = null
  if (title && title !== (props.node.title || '')) await renameNote(props.node.id, title)
}
function cancelRename() {
  state.renamingId = null
}
</script>

<template>
  <div class="tree-item">
    <div
      class="row"
      :class="{ active: state.currentId === node.id }"
      :style="{ paddingLeft: level * 16 + 'px' }"
      role="treeitem"
      :aria-level="level + 1"
      :aria-selected="state.currentId === node.id"
      :aria-expanded="node.children.length ? !!state.expanded[node.id] : undefined"
      tabindex="0"
      draggable="true"
      @click="emit('select', node.id)"
      @keydown.enter.prevent="emit('select', node.id)"
      @keydown.space.prevent="emit('select', node.id)"
      @keydown="onRowKey"
      @contextmenu.prevent.stop="emit('context', $event, node.id)"
      @dragstart="onDragStart"
      @dragover.prevent
      @drop.prevent="onDrop"
    >
      <button
        v-if="node.children.length"
        class="twisty"
        :aria-label="state.expanded[node.id] ? '折叠子笔记' : '展开子笔记'"
        @click.stop="toggle"
      >
        <Icon :name="state.expanded[node.id] ? 'chevron-down' : 'chevron-right'" :size="14" />
      </button>
      <span v-else class="twisty-spacer"></span>

      <input
        v-if="state.renamingId === node.id"
        ref="inputEl"
        class="tree-rename"
        :value="state.renameDraft"
        @input="state.renameDraft = $event.target.value"
        @keydown.stop
        @keydown.enter.prevent="commitRename"
        @keydown.esc.prevent="cancelRename"
        @blur="commitRename"
        @click.stop
        @dragstart.stop.prevent
      />
      <span v-else class="title">{{ node.title || '未命名笔记' }}</span>

      <span class="row-actions">
        <button title="新建子笔记" aria-label="新建子笔记" @click.stop="emit('add-child', node.id)">
          <Icon name="plus" :size="13" />
        </button>
        <button title="删除" aria-label="删除笔记" @click.stop="emit('remove', node.id)">
          <Icon name="trash" :size="13" />
        </button>
      </span>
    </div>
    <div
      v-if="state.expanded[node.id]"
      class="children"
      :style="{ '--guide-left': level * 16 + 16 + 'px' }"
    >
      <TreeItem
        v-for="child in node.children"
        :key="child.id"
        :node="child"
        :level="level + 1"
        @select="emit('select', $event)"
        @add-child="emit('add-child', $event)"
        @remove="emit('remove', $event)"
        @move="(a, b) => emit('move', a, b)"
        @context="(e, id) => emit('context', e, id)"
        @rename="emit('rename', $event)"
      />
    </div>
  </div>
</template>
