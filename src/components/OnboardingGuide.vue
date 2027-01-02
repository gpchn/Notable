<script setup>
import { computed, nextTick, onBeforeUnmount, onMounted, ref } from 'vue'
import Icon from './Icon.vue'

const emit = defineEmits(['close'])
const steps = [
  {
    title: '1 分钟上手 Notable',
    body: '我不用说明书堆文字，而是用高亮框带你点一遍真实界面：新建笔记、认识 AI 导学、找到设置。随时可按 Esc 或点右上角「退出」。',
    target: null,
    nextLabel: '开始导览',
    welcome: true
  },
  {
    title: '先亲手新建一篇笔记',
    body: '这是笔记树。点一下高亮的 + 新建一篇笔记，然后在右侧随便写一句。以后也可以按 Ctrl+T 新建。',
    target: '[data-guide="new-note"]',
    action: '[data-guide="new-note"]',
    actionHint: '点击高亮的 + 会自动进入下一步'
  },
  {
    title: '在右侧写，Ctrl+S 保存',
    body: '顶部标签切换已打开的笔记，下方是 Markdown 编辑器。默认手动保存：写完按 Ctrl+S 或点保存按钮；也可以在设置中开启自动保存。',
    target: '[data-guide="editor-bar"]',
    nextLabel: '下一步'
  },
  {
    title: '打开 Notable 独有的 AI 导学',
    body: '点一下高亮的「AI 导学」图标。它会围绕你的学习主题和已有笔记，一次只讲清一个知识点，边讲边问。',
    target: '[data-guide="nav-study"]',
    action: '[data-guide="nav-study"]',
    actionHint: '点击高亮的图标会自动进入下一步'
  },
  {
    title: 'AI 导学：边学边记',
    body: '点「新建学习」填一个想学会的主题。标题栏底部的进度条会随每次 AI 回复评估更新；左侧对话、右侧笔记：点「记入笔记」或划选回答后点「插入笔记」，内容会追加到笔记末尾。第一次使用请先在「设置 → AI 接口」配置模型。',
    target: '[data-guide="study-view"]',
    fallbackTarget: '[data-guide="nav-study"]'
  },
  {
    title: '打开设置看看',
    body: '点一下左下角高亮的齿轮。AI 接口、联网搜索、自动保存、导入导出、数据库加密、云同步和 MCP 都在这里。',
    target: '[data-guide="nav-settings"]',
    action: '[data-guide="nav-settings"]',
    actionHint: '点击高亮的齿轮会自动进入下一步'
  },
  {
    title: '以后在这里重看教程',
    body: '看设置页里的「本地数据 → 使用引导」，随时可以重新打开这个教程。换机前记得在「数据库加密」复制恢复密钥，或用「导入导出」备份。',
    target: '[data-guide="settings-page"]',
    fallbackTarget: '[data-guide="nav-settings"]',
    last: true,
    nextLabel: '完成'
  }
]

const step = ref(0)
const current = computed(() => steps[step.value])
const rect = ref(null)
const tooltipPos = ref({ left: 0, top: 0 })
const tooltipEl = ref(null)

let layoutFrame = 0
let retryTimer = null
let actionTimer = null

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

function positionTooltip(width = 340) {
  const w = Math.min(width, window.innerWidth - 24)
  const h = tooltipEl.value?.offsetHeight || 240
  const r = rect.value
  if (!r) {
    tooltipPos.value = {
      left: Math.round((window.innerWidth - w) / 2),
      top: Math.round(Math.max(12, (window.innerHeight - h) / 2))
    }
    return
  }
  const gap = 14
  const maxTop = Math.max(8, window.innerHeight - h - 8)
  const maxLeft = Math.max(8, window.innerWidth - w - 8)
  if (r.right + gap + w <= window.innerWidth - 8) {
    tooltipPos.value = {
      left: Math.round(r.right + gap),
      top: Math.round(clamp(r.top, 8, maxTop))
    }
  } else if (r.left - gap - w >= 8) {
    tooltipPos.value = {
      left: Math.round(r.left - gap - w),
      top: Math.round(clamp(r.top, 8, maxTop))
    }
  } else if (r.bottom + gap + h <= window.innerHeight - 8) {
    tooltipPos.value = {
      left: Math.round(clamp(r.left, 8, maxLeft)),
      top: Math.round(r.bottom + gap)
    }
  } else if (r.top - gap - h >= 8) {
    tooltipPos.value = {
      left: Math.round(clamp(r.left, 8, maxLeft)),
      top: Math.round(r.top - gap - h)
    }
  } else {
    tooltipPos.value = {
      left: Math.round(clamp((window.innerWidth - w) / 2, 8, maxLeft)),
      top: Math.round(clamp((window.innerHeight - h) / 2, 8, maxTop))
    }
  }
}

function applyLayout(attempt = 0) {
  clearTimeout(retryTimer)
  const stepDef = current.value
  if (!stepDef.target) {
    rect.value = null
    nextTick(() => positionTooltip())
    return
  }
  const el = findTarget(stepDef)
  if (!el) {
    if (attempt === 0) {
      // 视图切换时目标可能稍后才挂载，短暂重试。
      retryTimer = setTimeout(() => applyLayout(1), 80)
      rect.value = null
      nextTick(() => positionTooltip())
      return
    }
    if (attempt < 20) {
      retryTimer = setTimeout(() => applyLayout(attempt + 1), 80)
      rect.value = null
      nextTick(() => positionTooltip())
      return
    }
    rect.value = null
    nextTick(() => positionTooltip())
    return
  }
  if (attempt === 0) {
    const r0 = el.getBoundingClientRect()
    if (r0.top < 8 || r0.bottom > window.innerHeight - 8) {
      el.scrollIntoView({ block: 'nearest', inline: 'nearest' })
    }
  }
  const r = el.getBoundingClientRect()
  const pad = 6
  const top = Math.max(0, r.top - pad)
  const left = Math.max(0, r.left - pad)
  const bottom = Math.min(window.innerHeight, r.bottom + pad)
  const right = Math.min(window.innerWidth, r.right + pad)
  rect.value = {
    top,
    left,
    right,
    bottom,
    width: Math.max(0, right - left),
    height: Math.max(0, bottom - top)
  }
  nextTick(() => positionTooltip())
}

function scheduleLayout() {
  cancelAnimationFrame(layoutFrame)
  const run = () => {
    layoutFrame = requestAnimationFrame(() => applyLayout(0))
  }
  if (typeof requestAnimationFrame === 'function') run()
  else applyLayout(0)
}

function go(nextStep) {
  if (nextStep < 0 || nextStep >= steps.length) return
  clearTimeout(actionTimer)
  step.value = nextStep
  scheduleLayout()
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

onMounted(() => {
  window.addEventListener('keydown', onKey)
  window.addEventListener('resize', scheduleLayout)
  window.addEventListener('scroll', scheduleLayout, true)
  document.addEventListener('click', onClickCapture, true)
  nextTick(scheduleLayout)
})

onBeforeUnmount(() => {
  window.removeEventListener('keydown', onKey)
  window.removeEventListener('resize', scheduleLayout)
  window.removeEventListener('scroll', scheduleLayout, true)
  document.removeEventListener('click', onClickCapture, true)
  cancelAnimationFrame(layoutFrame)
  clearTimeout(retryTimer)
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
      role="dialog"
      aria-modal="true"
      aria-labelledby="guide-title"
      :style="{ left: tooltipPos.left + 'px', top: tooltipPos.top + 'px' }"
    >
      <div class="guide-head">
        <span class="guide-step-label">新手引导 · {{ step + 1 }} / {{ steps.length }}</span>
        <button class="guide-exit" @click="close">退出</button>
      </div>
      <h3 id="guide-title">{{ current.title }}</h3>
      <p class="guide-body">{{ current.body }}</p>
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
      <div class="guide-reopen">
        随时可按 Esc 退出 · 重看：设置 → 本地数据 → 使用引导
      </div>
    </div>
  </div>
</template>
