<script setup>
import { onBeforeUnmount, onMounted, ref, watch } from 'vue'
import { state, openNote, refreshGraph, selectGraphNode } from '../store.js'
import { computeGraphView } from '../lib/graph.js'
import {
  fibonacciSpherePoint,
  hitTestProjected,
  layoutSphereNodes,
  projectPoint
} from '../lib/graph3d.js'
import Icon from './Icon.vue'

const wrapEl = ref(null)
const canvasEl = ref(null)
let ctx = null
let raf = 0
let width = 0
let height = 0
let dpr = 1
let simNodes = []
let simEdges = []
let nodeById = new Map()
let projected = []
let yaw = 0.35
let pitch = -0.18
let zoom = 1
let yawVelocity = 0
let pitchVelocity = 0
let dragging = false
let dragMoved = false
let lastX = 0
let lastY = 0
let lastMoveTime = 0
let hoverId = null
let lastTime = 0
let needsDraw = true
let resizeObserver = null

const TAU = Math.PI * 2
const C = {
  ink: '#d7dae0',
  edge: '#ffffff',
  accent: '#61afef',
  accentInk: '#8cc8f8',
  selected: '#e5c07b',
  neighbor: '#56b6c2',
  match: '#98c379',
  board: '#c678dd'
}

function clamp(v, min, max) {
  return Math.max(min, Math.min(max, v))
}

function truncate(text, max = 18) {
  const s = String(text || '未命名笔记')
  return s.length > max ? `${s.slice(0, max)}…` : s
}

function buildGraph() {
  const view = computeGraphView({
    nodes: state.graphNodes || [],
    links: state.graphLinks || [],
    showParents: state.graphShowParents,
    showIsolated: state.graphShowIsolated
  })
  const oldPositions = new Map(simNodes.map((n) => [n.id, n]))
  const positions = layoutSphereNodes(view.nodes, view.edges, oldPositions)
  const posById = new Map(positions.map((p) => [p.id, p]))
  simNodes = view.nodes.map((node, i) => {
    const p = posById.get(node.id) || fibonacciSpherePoint(i, view.nodes.length)
    return {
      id: node.id,
      title: node.title || '未命名笔记',
      parent_id: node.parent_id,
      board_only: Boolean(node.board_only),
      degree: view.degrees.get(node.id) || 0,
      x: p.x,
      y: p.y,
      z: p.z
    }
  })
  nodeById = new Map(simNodes.map((n) => [n.id, n]))
  simEdges = view.edges.filter((edge) => nodeById.has(edge.source) && nodeById.has(edge.target))
  if (state.graphSelectedId != null && !nodeById.has(state.graphSelectedId)) {
    selectGraphNode(null)
  }
  invalidate()
}

function ensureFrame() {
  if (!raf) raf = requestAnimationFrame(frame)
}

function invalidate() {
  needsDraw = true
  ensureFrame()
}

function getBasis() {
  return {
    cosY: Math.cos(yaw),
    sinY: Math.sin(yaw),
    cosP: Math.cos(pitch),
    sinP: Math.sin(pitch)
  }
}

function draw() {
  if (!ctx || !width || !height) return
  ctx.clearRect(0, 0, width, height)
  const cx = width / 2
  const cy = height / 2
  const baseScale = Math.min(width, height) * 0.365 * zoom
  const basis = getBasis()

  projected = []
  const projectionById = new Map()
  for (const node of simNodes) {
    const p = projectPoint(
      node.x,
      node.y,
      node.z,
      cx,
      cy,
      baseScale,
      basis.cosY,
      basis.sinY,
      basis.cosP,
      basis.sinP
    )
    const baseSize = 2.2 + Math.min(4.8, Math.sqrt(node.degree) * 1.4)
    const item = {
      id: node.id,
      x: p.x,
      y: p.y,
      depth: p.depth,
      persp: p.persp,
      r: Math.max(1.8, baseSize * p.persp * Math.pow(zoom, 0.3))
    }
    projected.push(item)
    projectionById.set(node.id, item)
  }

  const query = state.graphSearch.trim().toLowerCase()
  const matchIds = new Set()
  if (query) {
    for (const node of simNodes) {
      if (node.title.toLowerCase().includes(query)) matchIds.add(node.id)
    }
  }
  const selectedId = state.graphSelectedId
  const activeSelected = selectedId != null && nodeById.has(selectedId) ? selectedId : null
  const hoverFocus =
    activeSelected == null && hoverId != null && nodeById.has(hoverId) ? hoverId : null
  const focusId = activeSelected ?? hoverFocus
  const neighbors = new Set()
  if (focusId != null) {
    for (const edge of simEdges) {
      if (edge.source === focusId) neighbors.add(edge.target)
      else if (edge.target === focusId) neighbors.add(edge.source)
    }
  }

  // Edges
  ctx.save()
  ctx.lineCap = 'round'
  for (const edge of simEdges) {
    const a = projectionById.get(edge.source)
    const b = projectionById.get(edge.target)
    if (!a || !b) continue
    const depthNorm = ((a.depth + b.depth) / 2 + 1) / 2
    let alpha =
      edge.kind === 'parent'
        ? 0.06 + depthNorm * 0.11
        : 0.11 + depthNorm * 0.27
    let highlighted = false
    if (focusId != null) {
      highlighted = edge.source === focusId || edge.target === focusId
      if (!highlighted) alpha *= 0.12
      else alpha = 0.82
    } else if (query) {
      const hit = matchIds.has(edge.source) || matchIds.has(edge.target)
      if (!hit) alpha *= 0.14
      else alpha = Math.min(1, alpha * 1.55)
    }
    ctx.globalAlpha = alpha
    ctx.strokeStyle = C.edge
    ctx.lineWidth = highlighted ? 1.4 : 0.8
    ctx.beginPath()
    ctx.moveTo(a.x, a.y)
    ctx.lineTo(b.x, b.y)
    ctx.stroke()
  }
  ctx.restore()

  // Nodes (far to near)
  const sorted = [...projected].sort((a, b) => a.depth - b.depth)
  for (const p of sorted) {
    const node = nodeById.get(p.id)
    if (!node) continue
    let color = node.board_only ? C.board : C.accent
    let dim = false
    if (focusId != null) {
      if (p.id === focusId) color = activeSelected != null ? C.selected : color
      else if (neighbors.has(p.id)) color = C.neighbor
      else dim = true
    } else if (query) {
      if (matchIds.has(p.id)) color = C.match
      else dim = true
    }
    const depthNorm = (p.depth + 1) / 2
    let alpha = 0.34 + depthNorm * 0.66
    if (dim) alpha *= 0.16
    if (p.id === hoverId) alpha = Math.max(alpha, 0.95)
    const hovered = p.id === hoverId
    const selected = p.id === focusId
    const radius = p.r * (hovered ? 1.3 : 1) * (selected ? 1.1 : 1)

    ctx.save()
    ctx.globalAlpha = alpha
    ctx.fillStyle = color
    ctx.beginPath()
    ctx.arc(p.x, p.y, radius, 0, TAU)
    ctx.fill()
    if (selected || hovered) {
      ctx.globalAlpha = Math.min(1, alpha + 0.15)
      ctx.strokeStyle = selected ? C.selected : C.accentInk
      ctx.lineWidth = 1.4
      ctx.beginPath()
      ctx.arc(p.x, p.y, radius + 3.5, 0, TAU)
      ctx.stroke()
    }
    ctx.restore()

    const forcedLabel =
      selected ||
      hovered ||
      neighbors.has(p.id) ||
      Boolean(query && matchIds.has(p.id))
    const depthLabel = clamp(
      (zoom * (0.55 + depthNorm * 0.45) - 0.72) / 0.14,
      0,
      1
    )
    if (!forcedLabel && depthLabel <= 0.02) continue
    const label = truncate(node.title, selected || hovered ? 24 : 16)
    ctx.save()
    ctx.globalAlpha = clamp((alpha + 0.2) * (forcedLabel ? 1 : depthLabel), 0, 1)
    ctx.font = selected || hovered
      ? '600 12px "Segoe UI", "Microsoft YaHei UI", sans-serif'
      : '12px "Segoe UI", "Microsoft YaHei UI", sans-serif'
    ctx.textBaseline = 'middle'
    let lx = p.x + radius + 6
    const tw = ctx.measureText(label).width
    if (lx + tw > width - 12) lx = p.x - radius - 6 - tw
    // 对齐到物理像素，避免动画旋转时文字亚像素采样产生闪烁抖动。
    lx = Math.round(lx * dpr) / dpr
    const ly = Math.round(p.y * dpr) / dpr
    ctx.fillStyle = selected || hovered ? C.ink : C.accentInk
    ctx.fillText(label, lx, ly)
    ctx.restore()
  }
}

function resize() {
  const wrap = wrapEl.value
  const canvas = canvasEl.value
  if (!wrap || !canvas) return
  width = wrap.clientWidth
  height = wrap.clientHeight
  dpr = window.devicePixelRatio || 1
  canvas.width = Math.max(1, Math.round(width * dpr))
  canvas.height = Math.max(1, Math.round(height * dpr))
  ctx = canvas.getContext('2d')
  if (!ctx) return
  ctx.setTransform(dpr, 0, 0, dpr, 0, 0)
  invalidate()
}

function frame(now) {
  raf = 0
  const animate = state.graphAnimate !== false
  if (!lastTime) lastTime = now
  const dt = Math.min(0.05, Math.max(0, (now - lastTime) / 1000))
  lastTime = now
  if (animate && !dragging) yaw += dt * 0.12
  if (!dragging) {
    const moving =
      Math.abs(yawVelocity) > 0.0005 || Math.abs(pitchVelocity) > 0.0005
    if (moving) {
      yaw += yawVelocity * dt
      pitch = clamp(pitch + pitchVelocity * dt, -1.15, 1.15)
      const damp = Math.pow(0.06, dt)
      yawVelocity *= damp
      pitchVelocity *= damp
    }
  }
  const orbiting =
    animate ||
    dragging ||
    Math.abs(yawVelocity) > 0.0005 ||
    Math.abs(pitchVelocity) > 0.0005
  if (needsDraw || orbiting) {
    needsDraw = false
    draw()
  }
  if (orbiting) {
    ensureFrame()
  } else {
    lastTime = 0
  }
}

function pointerPosition(e) {
  const canvas = canvasEl.value
  if (!canvas) return null
  const rect = canvas.getBoundingClientRect()
  return { x: e.clientX - rect.left, y: e.clientY - rect.top }
}

function onPointerDown(e) {
  if (e.button !== 0) return
  dragging = true
  dragMoved = false
  yawVelocity = 0
  pitchVelocity = 0
  lastX = e.clientX
  lastY = e.clientY
  lastMoveTime = performance.now()
  try {
    e.currentTarget.setPointerCapture(e.pointerId)
  } catch {}
  e.currentTarget.style.cursor = 'grabbing'
}

function onPointerMove(e) {
  const pos = pointerPosition(e)
  const canvas = canvasEl.value
  if (!canvas || !pos) return
  if (dragging) {
    const dx = e.clientX - lastX
    const dy = e.clientY - lastY
    if (Math.abs(dx) + Math.abs(dy) > 0) {
      dragMoved = dragMoved || Math.hypot(dx, dy) > 1.5
      yaw -= dx * 0.006
      pitch = clamp(pitch + dy * 0.006, -1.15, 1.15)
      const now = performance.now()
      const dt = Math.max(1, now - lastMoveTime) / 1000
      if (Math.hypot(dx, dy) > 0.1) {
        yawVelocity = clamp((-dx * 0.006) / dt, -5, 5)
        pitchVelocity = clamp((dy * 0.006) / dt, -5, 5)
      }
      lastMoveTime = now
    }
    lastX = e.clientX
    lastY = e.clientY
    invalidate()
    return
  }
  const hit = hitTestProjected(projected, pos.x, pos.y)
  if (hit !== hoverId) {
    hoverId = hit
    invalidate()
  }
  canvas.style.cursor = hit != null ? 'pointer' : 'grab'
}

function onPointerUp(e) {
  if (!dragging) return
  dragging = false
  const canvas = canvasEl.value
  if (canvas) {
    try {
      canvas.releasePointerCapture(e.pointerId)
    } catch {}
    const pos = pointerPosition(e)
    if (!dragMoved && pos) {
      const hit = hitTestProjected(projected, pos.x, pos.y)
      selectGraphNode(hit)
      if (hit == null) hoverId = null
      yawVelocity = 0
      pitchVelocity = 0
    } else if (performance.now() - lastMoveTime > 120) {
      yawVelocity = 0
      pitchVelocity = 0
    }
    canvas.style.cursor = hoverId != null ? 'pointer' : 'grab'
  }
  invalidate()
}

function onPointerCancel() {
  dragging = false
  yawVelocity = 0
  pitchVelocity = 0
  if (canvasEl.value) canvasEl.value.style.cursor = 'grab'
  invalidate()
}

function onPointerLeave() {
  if (dragging) return
  if (hoverId != null) invalidate()
  hoverId = null
  if (canvasEl.value) canvasEl.value.style.cursor = 'grab'
}

function onDoubleClick(e) {
  const pos = pointerPosition(e)
  if (!pos) return
  const hit = hitTestProjected(projected, pos.x, pos.y)
  if (hit != null) openNote(hit)
}

function onWheel(e) {
  e.preventDefault()
  const delta = e.deltaMode === 1 ? e.deltaY * 16 : e.deltaY
  zoom = clamp(zoom * Math.exp(-delta * 0.001), 0.55, 3)
  invalidate()
}

function onKeyDown(e) {
  if (e.defaultPrevented) return
  if (e.key === 'Escape' && state.graphSelectedId != null) {
    selectGraphNode(null)
  }
}

onMounted(() => {
  resize()
  resizeObserver = new ResizeObserver(resize)
  if (wrapEl.value) resizeObserver.observe(wrapEl.value)
  buildGraph()
  if (!state.graphLoaded && !state.graphLoading) refreshGraph()
  const canvas = canvasEl.value
  if (canvas) {
    canvas.addEventListener('pointerdown', onPointerDown)
    canvas.addEventListener('pointermove', onPointerMove)
    canvas.addEventListener('pointerup', onPointerUp)
    canvas.addEventListener('pointercancel', onPointerCancel)
    canvas.addEventListener('pointerleave', onPointerLeave)
    canvas.addEventListener('dblclick', onDoubleClick)
    canvas.addEventListener('wheel', onWheel, { passive: false })
  }
  window.addEventListener('keydown', onKeyDown)
  invalidate()
})

onBeforeUnmount(() => {
  cancelAnimationFrame(raf)
  raf = 0
  resizeObserver?.disconnect()
  const canvas = canvasEl.value
  if (canvas) {
    canvas.removeEventListener('pointerdown', onPointerDown)
    canvas.removeEventListener('pointermove', onPointerMove)
    canvas.removeEventListener('pointerup', onPointerUp)
    canvas.removeEventListener('pointercancel', onPointerCancel)
    canvas.removeEventListener('pointerleave', onPointerLeave)
    canvas.removeEventListener('dblclick', onDoubleClick)
    canvas.removeEventListener('wheel', onWheel)
  }
  window.removeEventListener('keydown', onKeyDown)
})

watch(
  () => [state.graphNodes, state.graphLinks, state.graphShowParents, state.graphShowIsolated],
  () => buildGraph()
)

watch(
  () => [state.graphAnimate, state.graphSearch, state.graphSelectedId],
  () => invalidate()
)
</script>

<template>
  <div class="graph-view" data-guide="graph-view">
    <div class="view-head" data-tauri-drag-region>
      <span class="view-title">关系图谱</span>
    </div>
    <div ref="wrapEl" class="graph-canvas-wrap">
      <canvas ref="canvasEl"></canvas>
      <div v-if="!state.graphNodes.length && !state.graphLoading" class="graph-empty">
        <div class="empty-icon"><Icon name="graph" :size="26" /></div>
        <p data-guide-avoid>还没有笔记可以绘制关系图谱</p>
      </div>
      <div v-if="state.graphLoading" class="graph-loading">加载中…</div>
    </div>
  </div>
</template>
