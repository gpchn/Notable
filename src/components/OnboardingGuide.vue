<script setup>
import { computed, nextTick, onBeforeUnmount, onMounted, ref } from 'vue'
import Icon from './Icon.vue'

const emit = defineEmits(['close'])
const steps = [
  {
    title: 'Notable 是什么？',
    focus: '给持续学习者的 AI 学习与知识工作台',
    highlights: [
      { title: '整理知识', text: 'Markdown 笔记树、双链、看板、知识图谱' },
      { title: 'AI 辅助', text: 'AI 导学边讲边问；AI 助手基于笔记问答与写作' },
      { title: '数据属于你', text: '本地加密存储、Markdown 数据包导入导出、可选端到端加密云同步' }
    ],
    body: '接下来跟着高亮位置点一遍：新建笔记 → 看板/图谱 → AI 助手与导学 → 设置与备份。约 2 分钟，随时可按 Esc 或点「退出」。',
    target: null,
    nextLabel: '开始导览',
    welcome: true
  },
  {
    title: '笔记树：新建笔记',
    focus: '点一下高亮的 +',
    body: '左侧可拖拽调整父子层级；右键可重命名、新建子笔记或删除。',
    target: '[data-guide="new-note"]',
    action: '[data-guide="new-note"]',
    actionHint: '点击高亮的 + 会自动进入下一步'
  },
  {
    title: '编辑器：写作与双链',
    focus: '写完后按 Ctrl+S 保存',
    body: '顶部标签切换笔记；支持 Markdown 和 [标题](note:ID) 双链，正文下方显示子笔记与反链。默认手动保存，可在设置开启自动保存。',
    target: '[data-guide="editor-bar"]'
  },
  {
    title: 'AI 可见性：私密区',
    focus: '右上角眼睛菜单设置 AI 可见性',
    body: '设为私密区后，整棵子树对 AI 助手、AI 导学和 MCP 都不可见；也可以给单篇笔记设置可见或隐藏例外。',
    target: '[data-guide="visibility"]',
    fallbackTarget: '[data-guide="editor-bar"]'
  },
  {
    title: '打开看板',
    focus: '点高亮的看板图标',
    body: '用列和卡片组织任务。',
    target: '[data-guide="nav-boards"]',
    action: '[data-guide="nav-boards"]',
    actionHint: '点击高亮的图标会自动进入下一步'
  },
  {
    title: '看板：卡片就是笔记',
    focus: '每张卡片都是一篇笔记',
    body: '可拖拽卡片跨列排序；列内 + 会新建看板专属笔记和卡片，删卡片不会删除笔记。',
    target: '[data-guide="board-view"]',
    fallbackTarget: '[data-guide="nav-boards"]'
  },
  {
    title: '打开知识图谱',
    focus: '点高亮的图谱图标',
    body: '查看笔记之间的关联。',
    target: '[data-guide="nav-graph"]',
    action: '[data-guide="nav-graph"]',
    actionHint: '点击高亮的图标会自动进入下一步'
  },
  {
    title: '知识图谱',
    focus: '双链与父子关系一图看清',
    body: '左侧按年份筛选笔记；右侧 3D 图支持拖拽旋转、滚轮缩放，可开关孤立笔记和动画。',
    target: '[data-guide="graph-view"]',
    fallbackTarget: '[data-guide="nav-graph"]'
  },
  {
    title: '打开搜索',
    focus: '点高亮的搜索图标',
    body: '按标题和正文查找笔记。',
    target: '[data-guide="nav-search"]',
    action: '[data-guide="nav-search"]',
    actionHint: '点击高亮的图标会自动进入下一步'
  },
  {
    title: '搜索',
    focus: '输入关键词立即查找',
    body: '在左侧搜索框输入标题或正文关键词，点击结果直接打开笔记。',
    target: '[data-guide="sidebar-search"]',
    fallbackTarget: '[data-guide="nav-search"]'
  },
  {
    title: '打开回收站',
    focus: '点高亮的回收站图标',
    body: '删除的笔记会先进入这里。',
    target: '[data-guide="nav-trash"]',
    action: '[data-guide="nav-trash"]',
    actionHint: '点击高亮的图标会自动进入下一步'
  },
  {
    title: '回收站',
    focus: '可还原，也可彻底清空',
    body: '删除的笔记及子笔记会进入回收站；可单独还原、永久删除，或一次清空。',
    target: '[data-guide="sidebar-trash"]',
    fallbackTarget: '[data-guide="nav-trash"]'
  },
  {
    title: '打开 AI 助手',
    focus: '点高亮的 AI 助手图标',
    body: '基于笔记问答与写作。',
    target: '[data-guide="nav-ai"]',
    action: '[data-guide="nav-ai"]',
    actionHint: '点击高亮的图标会自动进入下一步'
  },
  {
    title: 'AI 助手',
    focus: '问答、写作、搜索与看板操作',
    body: '回答前会检索你的笔记，可联网搜索和找图；写入操作先进入待确认队列，由你批量确认或拒绝。',
    target: '[data-guide="ai-panel"]',
    fallbackTarget: '[data-guide="nav-ai"]'
  },
  {
    title: '打开 AI 导学',
    focus: '点高亮的 AI 导学图标',
    body: '围绕主题和已有笔记边讲边问。',
    target: '[data-guide="nav-study"]',
    action: '[data-guide="nav-study"]',
    actionHint: '点击高亮的图标会自动进入下一步'
  },
  {
    title: 'AI 导学',
    focus: '点「新建学习」就能开始',
    body: '左侧学习记录、中间对话、右侧笔记编辑器；标题栏显示 AI 评估的学习进度。划选回答可复制、引用或插入笔记末尾。第一次使用先在 设置 → AI 接口 配置模型。',
    target: '[data-guide="study-view"]',
    fallbackTarget: '[data-guide="nav-study"]'
  },
  {
    title: '打开设置',
    focus: '点高亮的齿轮',
    body: '接口、搜索、同步和备份都在这里。',
    target: '[data-guide="nav-settings"]',
    action: '[data-guide="nav-settings"]',
    actionHint: '点击高亮的齿轮会自动进入下一步'
  },
  {
    title: '设置',
    focus: 'AI 接口、搜索、同步与导入导出',
    body: '配置 AI 接口与联网搜索、自动保存、MCP（默认只读，写权限单独开关）、端到端加密云同步和 Markdown 数据包导入导出。',
    target: '[data-guide="settings-content"]',
    fallbackTarget: '[data-guide="nav-settings"]'
  },
  {
    title: '数据备份与重看教程',
    focus: '设置 → 帮助 → 使用引导',
    body: '随时可在这里重看教程；换机前在「数据库加密」复制恢复密钥，或用「导入导出」备份 Markdown 数据包。',
    target: '[data-guide="settings-guide"]',
    fallbackTarget: '[data-guide="nav-settings"]',
    last: true,
    nextLabel: '完成'
  }
]

const step = ref(0)
const current = computed(() => steps[step.value])
const rect = ref(null)
const tooltipPos = ref(null)
const tooltipEl = ref(null)

let layoutFrame = 0
let trackTimer = null
let actionTimer = null
let pendingScroll = false
let rectSignature = ''

function clamp(v, min, max) {
  return Math.max(min, Math.min(max, v))
}

function findTarget(stepDef) {
  const selectors = [stepDef.target, stepDef.fallbackTarget].filter(Boolean)
  for (const selector of selectors) {
    const el = document.querySelector(selector)
    if (!el) continue
    const r = el.getBoundingClientRect()
    if (r.width > 0 && r.height > 0) return el
  }
  return null
}

function ensureTargetVisible(el) {
  const r = el.getBoundingClientRect()
  const margin = 16
  if (
    r.top < margin ||
    r.left < margin ||
    r.bottom > window.innerHeight - margin ||
    r.right > window.innerWidth - margin
  ) {
    el.scrollIntoView({ block: 'center', inline: 'center' })
    return true
  }
  return false
}

function overlapArea(a, b) {
  const w = Math.min(a.left + a.width, b.left + b.width) - Math.max(a.left, b.left)
  const h = Math.min(a.top + a.height, b.top + b.height) - Math.max(a.top, b.top)
  return w > 0 && h > 0 ? w * h : 0
}

function positionTooltip() {
  const r = rect.value
  if (!r) {
    tooltipPos.value = null
    return
  }
  const w = tooltipEl.value?.offsetWidth || Math.min(420, window.innerWidth - 32)
  const h = tooltipEl.value?.offsetHeight || 320
  const margin = 16
  const gap = 10
  const maxLeft = Math.max(margin, window.innerWidth - w - margin)
  const maxTop = Math.max(margin, window.innerHeight - h - margin)
  const place = (left, top) => ({
    left: Math.round(clamp(left, margin, maxLeft)),
    top: Math.round(clamp(top, margin, maxTop))
  })
  // 只贴着高亮区域四周放：优先不遮住目标，其次离目标最近。
  const candidates = [
    place(r.right + gap, r.top),
    place(r.left - gap - w, r.top),
    place(r.left, r.bottom + gap),
    place(r.left, r.top - gap - h),
    place(r.right - w, r.top),
    place(r.left, r.top)
  ]
  const controls = document.querySelector('.window-controls-overlay')?.getBoundingClientRect()
  const avoidRects = [...document.querySelectorAll('[data-guide-avoid]')]
    .map((el) => el.getBoundingClientRect())
    .filter((box) => box.width > 0 && box.height > 0)
  let best = candidates[0]
  let bestScore = Infinity
  for (const pos of candidates) {
    const box = { left: pos.left, top: pos.top, width: w, height: h }
    const targetOverlap = overlapArea(box, r)
    const avoidOverlap = avoidRects.reduce((sum, avoid) => sum + overlapArea(box, avoid), 0)
    const controlOverlap = controls ? overlapArea(box, controls) : 0
    const centerDist = Math.hypot(
      pos.left + w / 2 - (r.left + r.width / 2),
      pos.top + h / 2 - (r.top + r.height / 2)
    )
    const score =
      targetOverlap * 50 + avoidOverlap * 80 + controlOverlap * 8 + centerDist * 0.05
    if (score < bestScore) {
      bestScore = score
      best = pos
    }
  }
  tooltipPos.value = best
}

function scheduleTooltipPosition() {
  nextTick(() => positionTooltip())
}

function setRect(next) {
  if (!next) {
    if (rectSignature === 'none' && rect.value === null) return
    rectSignature = 'none'
    rect.value = null
    scheduleTooltipPosition()
    return
  }
  const signature = `${next.left},${next.top},${next.width},${next.height}`
  if (signature === rectSignature) return
  rectSignature = signature
  rect.value = next
  scheduleTooltipPosition()
}

function updateLayout(allowScroll = false) {
  const stepDef = current.value
  if (!stepDef.target) {
    setRect(null)
    return true
  }
  const el = findTarget(stepDef)
  if (!el) {
    setRect(null)
    return false
  }
  if (allowScroll && ensureTargetVisible(el)) {
    // 滚动后下一帧再测量，避免拿到过渡中的旧位置。
    layoutFrame = requestAnimationFrame(() => updateLayout(false))
  }
  const r = el.getBoundingClientRect()
  const pad = 5
  const left = Math.max(0, Math.floor(r.left - pad))
  const top = Math.max(0, Math.floor(r.top - pad))
  const right = Math.min(window.innerWidth, Math.ceil(r.right + pad))
  const bottom = Math.min(window.innerHeight, Math.ceil(r.bottom + pad))
  if (right <= left || bottom <= top) {
    setRect(null)
    return false
  }
  setRect({ top, left, right, bottom, width: right - left, height: bottom - top })
  return true
}

function scheduleLayout(allowScroll = false) {
  if (allowScroll) pendingScroll = true
  cancelAnimationFrame(layoutFrame)
  const run = () => {
    layoutFrame = requestAnimationFrame(() => {
      const scroll = pendingScroll
      pendingScroll = false
      updateLayout(scroll)
    })
  }
  if (typeof requestAnimationFrame === 'function') run()
  else {
    const scroll = pendingScroll
    pendingScroll = false
    updateLayout(scroll)
  }
}

function startTracking() {
  clearInterval(trackTimer)
  // 视图切换、异步内容撑高或窗口变化后持续校准高亮框位置。
  trackTimer = setInterval(() => updateLayout(false), 80)
}

function go(nextStep) {
  if (nextStep < 0 || nextStep >= steps.length) return
  clearTimeout(actionTimer)
  step.value = nextStep
  rectSignature = ''
  scheduleTooltipPosition()
  scheduleLayout(true)
}

function next() {
  if (current.value.last) close()
  else go(step.value + 1)
}

function prev() {
  if (step.value > 0) go(step.value - 1)
}

function close() {
  emit('close')
}

function onClickCapture(e) {
  const action = current.value.action
  if (!action) return
  const target = e.target?.closest?.(action)
  if (!target) return
  clearTimeout(actionTimer)
  actionTimer = setTimeout(() => {
    if (step.value < steps.length - 1) next()
  }, 60)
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

function onViewportChange() {
  scheduleLayout(false)
  scheduleTooltipPosition()
}

onMounted(() => {
  window.addEventListener('keydown', onKey)
  window.addEventListener('resize', onViewportChange)
  window.addEventListener('scroll', onViewportChange, true)
  document.addEventListener('click', onClickCapture, true)
  startTracking()
  scheduleTooltipPosition()
  scheduleLayout(true)
})

onBeforeUnmount(() => {
  window.removeEventListener('keydown', onKey)
  window.removeEventListener('resize', onViewportChange)
  window.removeEventListener('scroll', onViewportChange, true)
  document.removeEventListener('click', onClickCapture, true)
  cancelAnimationFrame(layoutFrame)
  clearInterval(trackTimer)
  clearTimeout(actionTimer)
})
</script>

<template>
  <div class="guide-layer">
    <template v-if="rect">
      <div
        class="guide-block"
        :style="{ left: 0, top: 0, width: '100%', height: rect.top + 'px' }"
      ></div>
      <div
        class="guide-block"
        :style="{
          left: 0,
          top: rect.bottom + 'px',
          width: '100%',
          bottom: 0
        }"
      ></div>
      <div
        class="guide-block"
        :style="{
          left: 0,
          top: rect.top + 'px',
          width: rect.left + 'px',
          height: rect.height + 'px'
        }"
      ></div>
      <div
        class="guide-block"
        :style="{
          left: rect.right + 'px',
          top: rect.top + 'px',
          right: 0,
          height: rect.height + 'px'
        }"
      ></div>
      <div
        class="guide-spotlight"
        :style="{
          left: rect.left + 'px',
          top: rect.top + 'px',
          width: rect.width + 'px',
          height: rect.height + 'px'
        }"
      ></div>
      <div
        v-if="!current.action"
        class="guide-hole-blocker"
        :style="{
          left: rect.left + 'px',
          top: rect.top + 'px',
          width: rect.width + 'px',
          height: rect.height + 'px'
        }"
      ></div>
    </template>
    <div v-else class="guide-block guide-full-block"></div>

    <div
      ref="tooltipEl"
      class="guide-tooltip"
      :class="{ centered: !current.target }"
      role="dialog"
      aria-modal="true"
      aria-labelledby="guide-title"
      :style="
        tooltipPos
          ? { left: tooltipPos.left + 'px', top: tooltipPos.top + 'px' }
          : null
      "
    >
      <div class="guide-head">
        <span class="guide-step-label">新手引导 · {{ step + 1 }} / {{ steps.length }}</span>
        <button class="guide-exit" @click="close">退出</button>
      </div>
      <h3 id="guide-title">{{ current.title }}</h3>
      <p v-if="current.focus" class="guide-focus">{{ current.focus }}</p>
      <ul v-if="current.highlights" class="guide-highlights">
        <li v-for="item in current.highlights" :key="item.title">
          <strong>{{ item.title }}</strong>
          <span>{{ item.text }}</span>
        </li>
      </ul>
      <p v-if="current.body" class="guide-body">{{ current.body }}</p>
      <div v-if="current.actionHint" class="guide-action-hint">
        <Icon name="sparkles" :size="12" /> {{ current.actionHint }}
      </div>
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
          <button v-if="!current.welcome" class="ghost" @click="prev">上一步</button>
          <button class="primary" @click="next">{{ current.nextLabel || '下一步' }}</button>
        </div>
      </div>
    </div>
  </div>
</template>
