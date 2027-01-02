<script setup>
import { computed, onBeforeUnmount, onMounted, ref } from 'vue'
import Icon from './Icon.vue'

const emit = defineEmits(['close'])
const steps = [
  {
    icon: 'note',
    title: '用笔记树组织知识',
    points: [
      '左侧「笔记树」新建笔记；拖动笔记可调整层级，右键可重命名、新建子笔记或删除。',
      '顶部标签切换已打开的笔记，Ctrl+T 新建、Ctrl+W 关闭。',
      '默认手动保存：点保存按钮或按 Ctrl+S；也可在设置 → 编辑中开启自动保存。'
    ]
  },
  {
    icon: 'board',
    title: '看板、图谱与搜索',
    points: [
      '活动栏的「看板」用列和卡片组织任务，卡片本身就是一篇笔记。',
      '「知识图谱」展示笔记之间的双向链接和父子关系。',
      '「搜索」按标题和正文查找；删除的笔记先进入「回收站」，可随时还原。'
    ]
  },
  {
    icon: 'sparkles',
    title: '受控使用 AI 助手与导学',
    points: [
      '先在设置 → AI 接口配置提供商和 Key；默认的 Notable AI 登录云服务后即可使用。',
      'AI 助手可检索笔记、回答问题并写入笔记，写入前会在对话中请你确认。',
      'AI 导学会边讲边问，点击「记入笔记」或划选回答后点「插入笔记」，内容才会保存。',
      '编辑器右上角的可见性菜单可把笔记设为私密区，AI 与 MCP 都不会读取。'
    ]
  },
  {
    icon: 'settings',
    title: '数据与设置',
    points: [
      '左下角齿轮打开设置：可调整 AI、联网搜索、自动保存、导入导出、数据库加密、云同步和 MCP。',
      '导入导出支持可往返的 Markdown 数据包，方便备份或迁移到其他工具。',
      '笔记保存在本机加密数据库中；换机或重装前请在设置里复制并备份恢复密钥。'
    ]
  }
]
const step = ref(0)
const current = computed(() => steps[step.value])
const last = computed(() => step.value === steps.length - 1)

function next() {
  if (last.value) close()
  else step.value += 1
}
function prev() {
  if (step.value > 0) step.value -= 1
}
function close() {
  emit('close')
}
function onKey(e) {
  if (e.key === 'Escape') {
    e.preventDefault()
    close()
  } else if (e.key === 'ArrowRight') {
    e.preventDefault()
    next()
  } else if (e.key === 'ArrowLeft') {
    e.preventDefault()
    prev()
  }
}
onMounted(() => window.addEventListener('keydown', onKey))
onBeforeUnmount(() => window.removeEventListener('keydown', onKey))
</script>

<template>
  <div class="modal-mask" @click.self="close">
    <div
      class="modal guide-modal"
      role="dialog"
      aria-modal="true"
      aria-labelledby="guide-title"
    >
      <div class="guide-head">
        <span class="guide-step-label">新手指引 · {{ step + 1 }} / {{ steps.length }}</span>
        <button class="icon-btn" title="关闭" aria-label="关闭" @click="close">
          <Icon name="x" :size="14" />
        </button>
      </div>
      <div class="guide-hero">
        <span class="guide-icon"><Icon :name="current.icon" :size="20" /></span>
        <h3 id="guide-title">{{ current.title }}</h3>
      </div>
      <ul class="guide-list">
        <li v-for="p in current.points" :key="p">{{ p }}</li>
      </ul>
      <div class="guide-footer">
        <div class="guide-dots" aria-hidden="true">
          <span
            v-for="(_, i) in steps"
            :key="i"
            class="guide-dot"
            :class="{ active: i === step }"
          ></span>
        </div>
        <div class="guide-actions">
          <button v-if="!last" class="ghost" @click="close">跳过</button>
          <button v-if="step > 0" class="ghost" @click="prev">上一步</button>
          <button class="primary" @click="next">{{ last ? '开始使用' : '下一步' }}</button>
        </div>
      </div>
    </div>
  </div>
</template>
