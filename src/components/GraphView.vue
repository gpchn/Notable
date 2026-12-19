<script setup>
import { onBeforeUnmount, onMounted, ref, watch } from 'vue'
import { state, openNote, refreshGraph, selectGraphNode } from '../store.js'
import { computeGraphView } from '../lib/graph.js'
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
let dragging = false
let dragMoved = false
let lastX = 0
let lastY = 0
let hoverId = null
let lastTime = 0
let needsDraw = true
let stars = []
let resizeObserver = null

const C = {
  bg: '#282c34',
  ink: '#d7dae0',
  accent: '#61afef',
  accentInk: '#8cc8f8',
  border: '#3a3f4b',
  muted: '#7f848e',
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
  const activeNodes = view.nodes
  const visibleEdges = view.edges
  const degree = view.degrees
  const oldPositions = new Map(simNodes.map((n) => [n.id, n]))
  const count = activeNodes.length
  const nextNodes = []
  activeNodes.forEach((node, i) => {
    const prev = oldPositions.get(node.id)
    let x
    let y
    let z
    if (prev) {
      x = prev.x
      y = prev.y
      z = prev.z
    } else {
      const phi = Math.acos(1 - (2 * (i + 0.5)) / Math.max(1, count))
      const theta = Math.PI * (1 + Math.sqrt(5)) * (i + 0.5)
      x = Math.cos(theta) * Math.sin(phi)
      y = Math.sin(theta) * Math.sin(phi)
      z = Math.cos(phi)
    }
    const len = Math.hypot(x, y, z) || 1
    nextNodes.push({
      id: node.id,
      title: node.title || '未命名笔记',
      parent_id: node.parent_id,
      board_only: node.board_only,
      degree: degree.get(node.id) || 0,
      x: x / len,
      y: y / len,
      z: z / len
    })
  })
  const index = new Map(nextNodes.map((n, i) => [n.id, i]))
  const iterations = Math.min(90, Math.max(45, 30 + count))
  const repulsionLimit = 220
  const stride = count > repulsionLimit ? Math.ceil(count / 150) : 1
  for (let iter = 0; iter < iterations; iter++) {
    for (let i = 0; i < count; i++) {
      const a = nextNodes[i]
      for (let j = i + stride; j < count; j += stride) {
        const b = nextNodes[j]
        let dx = a.x - b.x
        let dy = a.y - b.y
        let dz = a.z - b.z
        let d2 = dx * dx + dy * dy + dz * dz
        if (d2 < 0.0001) {
          dx = (a.id % 7) * 0.00001 + 0.0001
          dy = (b.id % 5) * 0.00001 + 0.0001
          dz = 0.0001
          d2 = dx * dx + dy * dy + dz * dz
        }
        if (d2 < 1.0) {
          const f = 0.0011 / (d2 + 0.02)
          dx *= f
          dy *= f
          dz *= f
          a.x += dx
          a.y += dy
          a.z += dz
          b.x -= dx
          b.y -= dy
          b.z -= dz
        }
      }
    }
    for (const edge of visibleEdges) {
      const ai = index.get(edge.source)
      const bi = index.get(edge.target)
      if (ai == null || bi == null) continue
      const a = nextNodes[ai]
      const b = nextNodes[bi]
      let dx = b.x - a.x
      let dy = b.y - a.y
      let dz = b.z - a.z
      const d = Math.sqrt(dx * dx + dy * dy + dz * dz) || 0.001
      const target = edge.kind === 'parent' ? 0.74 : 0.6
      const f = ((d - target) * (edge.kind === 'parent' ? 0.007 : 0.017)) / d
      dx *= f
      dy *= f
      dz *= f
      a.x += dx
      a.y += dy
      a.z += dz
      b.x -= dx
      b.y -= dy
      b.z -= dz
    }
    for (const node of nextNodes) {
      const len = Math.hypot(node.x, node.y, node.z) || 1
      node.x /= len
      node.y /= len
      node.z /= len
    }
  }
  simNodes = nextNodes
  simEdges = visibleEdges
  nodeById = new Map(simNodes.map((n) => [n.id, n]))
  if (state.graphSelectedId != null && !nodeById.has(state.graphSelectedId)) {
    selectGraphNode(null)
  }
  invalidate()
}

function ensureFrame() {
  if (!raf) {
    lastTime = 0
    raf = requestAnimationFrame(frame)
  }
}

function invalidate() {
  needsDraw = true
  ensureFrame()
}

function projectPoint(x, y, z, cx, cy, baseScale, cosY, sinY, cosP, sinP) {
  const x1 = x * cosY - z * sinY
  const z1 = x * sinY + z * cosY
  const y1 = y * cosP - z1 * sinP
  const z2 = y * sinP + z1 * cosP
  const fov = 3.2
  const persp = fov / (fov - z2)
  const scale = baseScale * persp
  return {
    x: cx + x1 * scale,
    y: cy - y1 * scale,
    depth: z2,
    persp
  }
}

function hitTest(px, py) {
  let best = null
  let bestDist = Infinity
  for (const p of projected) {
    const dist = Math.hypot(px - p.x, py - p.y)
    if (dist <= p.r + 8 && dist < bestDist) {
      best = p.id
      bestDist = dist
    }
  }
  return best
}

function makeStars() {
  stars = []
  let seed = 1337
  const rand = () => {
    seed = (seed * 16807) % 2147483647
    return (seed - 1) / 2147483646
  }
  for (let i = 0; i < 90; i++) {
    stars.push({
      x: rand(),
      y: rand(),
      r: 0.5 + rand() * 1.1,
      phase: rand() * Math.PI * 2,
      speed: 0.0004 + rand() * 0.0008
    })
  }
}

function draw(time) {
  if (!ctx || !width || !height) return
  ctx.clearRect(0, 0, width, height)
  const cx = width / 2
  const cy = height / 2

  const halo = ctx.createRadialGradient(cx, cy, 0, cx, cy, Math.min(width, height) * 0.48)
  halo.addColorStop(0, 'rgba(97, 175, 239, 0.11)')
  halo.addColorStop(0.55, 'rgba(97, 175, 239, 0.035)')
  halo.addColorStop(1, 'rgba(40, 44, 52, 0)')
  ctx.fillStyle = halo
  ctx.fillRect(0, 0, width, height)

  ctx.save()
  for (const star of stars) {
    const alpha = 0.1 + 0.14 * (0.5 + 0.5 * Math.sin(time * star.speed + star.phase))
    ctx.globalAlpha = alpha
    ctx.fillStyle = C.ink
    ctx.beginPath()
    ctx.arc(star.x * width, star.y * height, star.r, 0, Math.PI * 2)
    ctx.fill()
  }
  ctx.restore()

  const animate = state.graphAnimate !== false
  const baseScale = Math.min(width, height) * 0.35 * zoom
  const cosY = Math.cos(yaw)
  const sinY = Math.sin(yaw)
  const cosP = Math.cos(pitch)
  const sinP = Math.sin(pitch)

  // 稀疏球体经纬线，增强球形纵深感
  const rings = [
    (t) => [Math.cos(t), Math.sin(t), 0],
    (t) => [Math.cos(t), 0, Math.sin(t)],
    (t) => [0, Math.cos(t), Math.sin(t)]
  ]
  ctx.save()
  ctx.strokeStyle = C.accent
  ctx.globalAlpha = 0.055
  ctx.lineWidth = 1
  for (const ring of rings) {
    ctx.beginPath()
    for (let k = 0; k <= 64; k++) {
      const t = (k / 64) * Math.PI * 2
      const [rx, ry, rz] = ring(t)
      const p = projectPoint(rx, ry, rz, cx, cy, baseScale, cosY, sinY, cosP, sinP)
      if (k === 0) ctx.moveTo(p.x, p.y)
      else ctx.lineTo(p.x, p.y)
    }
    ctx.closePath()
    ctx.stroke()
  }
  ctx.restore()

  projected = []
  const projById = new Map()
  for (const node of simNodes) {
    const p = projectPoint(node.x, node.y, node.z, cx, cy, baseScale, cosY, sinY, cosP, sinP)
    const baseSize = 2.4 + Math.min(5.2, Math.sqrt(node.degree) * 1.5)
    const item = {
      id: node.id,
      x: p.x,
      y: p.y,
      depth: p.depth,
      persp: p.persp,
      r: Math.max(2, baseSize * p.persp * Math.pow(zoom, 0.35))
    }
    projected.push(item)
    projById.set(node.id, item)
  }

  const query = state.graphSearch.trim().toLowerCase()
  const matchIds = new Set()
  if (query) {
    for (const node of simNodes) {
      if (node.title.toLowerCase().includes(query)) matchIds.add(node.id)
    }
  }
  const selectedId = state.graphSelectedId
  const activeSelected =
    selectedId != null && nodeById.has(selectedId) ? selectedId : null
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


  // 连线
  ctx.save()
  ctx.lineCap = 'round'
  simEdges.forEach((edge, edgeIndex) => {
    const a = projById.get(edge.source)
    const b = projById.get(edge.target)
    if (!a || !b) return
    const depthNorm = ((a.depth + b.depth) / 2 + 1) / 2
    let alpha =
      (edge.kind === 'parent' ? 0.12 : 0.2) +
      depthNorm * (edge.kind === 'parent' ? 0.14 : 0.38)
    let highlighted = false
    if (focusId != null) {
      highlighted = edge.source === focusId || edge.target === focusId
      if (!highlighted) alpha *= 0.18
      else alpha = 0.9
    } else if (query) {
      const hit = matchIds.has(edge.source) || matchIds.has(edge.target)
      if (!hit) alpha *= 0.22
      else alpha = Math.min(1, alpha * 1.4)
    }
    ctx.globalAlpha = alpha
    ctx.strokeStyle = highlighted ? C.selected : C.accent
    ctx.lineWidth = highlighted ? 1.7 : 1
    ctx.setLineDash(edge.kind === 'parent' ? [4, 5] : [])
    ctx.beginPath()
    ctx.moveTo(a.x, a.y)
    ctx.lineTo(b.x, b.y)
    ctx.stroke()
    if (highlighted && animate) {
      const t = (time * 0.00035 + edgeIndex * 0.17) % 1
      const px = a.x + (b.x - a.x) * t
      const py = a.y + (b.y - a.y) * t
      ctx.setLineDash([])
      ctx.globalAlpha = 0.95
      ctx.fillStyle = C.selected
      ctx.shadowColor = C.selected
      ctx.shadowBlur = 10
      ctx.beginPath()
      ctx.arc(px, py, 1.8, 0, Math.PI * 2)
      ctx.fill()
      ctx.shadowBlur = 0
    }
  })
  ctx.restore()

  // 节点（远的先画）
  const sorted = [...projected].sort((a, b) => a.depth - b.depth)
  const fadeThreshold = 0.79
  for (const p of sorted) {
    const node = nodeById.get(p.id)
    if (!node) continue
    let color = node.board_only ? C.board : C.accent
    let dim = false
    if (focusId != null) {
      if (p.id === focusId) color = activeSelected != null ? C.selected : C.accentInk
      else if (neighbors.has(p.id)) color = C.neighbor
      else dim = true
    } else if (query) {
      if (matchIds.has(p.id)) color = C.match
      else dim = true
    }
    const depthAlpha = 0.42 + ((p.depth + 1) / 2) * 0.58
    let alpha = depthAlpha
    if (dim) alpha *= 0.2
    if (p.id === hoverId) alpha = Math.max(alpha, 0.95)
    const hovered = p.id === hoverId
    const selected = p.id === focusId
    const radius = p.r * (hovered ? 1.35 : 1)
    ctx.save()
    ctx.globalAlpha = alpha
    ctx.shadowColor = color
    ctx.shadowBlur = selected || hovered ? radius * 5 : radius * 2.6
    ctx.fillStyle = color
    ctx.beginPath()
    ctx.arc(p.x, p.y, radius, 0, Math.PI * 2)
    ctx.fill()
    ctx.shadowBlur = 0
    ctx.globalAlpha = Math.min(1, alpha + 0.12)
    ctx.fillStyle = 'rgba(255, 255, 255, 0.38)'
    ctx.beginPath()
    ctx.arc(p.x - radius * 0.25, p.y - radius * 0.25, Math.max(0.6, radius * 0.32), 0, Math.PI * 2)
    ctx.fill()
    ctx.restore()

    const depthScore = 0.55 + ((p.depth + 1) / 2) * 0.45
    const fadeVisible = zoom * depthScore >= fadeThreshold
    const showLabel =
      selected ||
      hovered ||
      neighbors.has(p.id) ||
      (query && matchIds.has(p.id)) ||
      fadeVisible
    if (showLabel) {
      const label = truncate(node.title, selected || hovered ? 26 : 18)
      ctx.save()
      ctx.globalAlpha = clamp(alpha + 0.25, 0, 1)
      ctx.font = selected || hovered
        ? '600 12.5px "Segoe UI", "Microsoft YaHei UI", sans-serif'
        : '12px "Segoe UI", "Microsoft YaHei UI", sans-serif'
      ctx.textBaseline = 'middle'
      let lx = p.x + radius + 6
      const tw = ctx.measureText(label).width
      if (lx + tw > width - 12) lx = p.x - radius - 6 - tw
      const ly = p.y
      ctx.lineWidth = 3.5
      ctx.strokeStyle = C.bg
      ctx.strokeText(label, lx, ly)
      ctx.fillStyle = selected || hovered ? C.ink : C.accentInk
      ctx.fillText(label, lx, ly)
      ctx.restore()
    }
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
  ctx.setTransform(dpr, 0, 0, dpr, 0, 0)
  invalidate()
}

function frame(now) {
  raf = 0
  const animate = state.graphAnimate !== false
  if (animate) {
    if (!lastTime) lastTime = now
    const dt = Math.min(0.05, (now - lastTime) / 1000)
    lastTime = now
    if (!dragging) yaw += dt * 0.13
    draw(now)
    ensureFrame()
    return
  }
  lastTime = 0
  if (needsDraw) {
    needsDraw = false
    draw(0)
  }
  if (needsDraw) ensureFrame()
}

function onPointerDown(e) {
  if (e.button !== 0) return
  dragging = true
  dragMoved = false
  lastX = e.clientX
  lastY = e.clientY
  try {
    e.currentTarget.setPointerCapture(e.pointerId)
  } catch {}
  e.currentTarget.style.cursor = 'grabbing'
}

function onPointerMove(e) {
  const canvas = canvasEl.value
  if (!canvas) return
  const rect = canvas.getBoundingClientRect()
  const px = e.clientX - rect.left
  const py = e.clientY - rect.top
  if (dragging) {
    const dx = e.clientX - lastX
    const dy = e.clientY - lastY
    if (Math.abs(dx) + Math.abs(dy) > 0) dragMoved = dragMoved || Math.hypot(dx, dy) > 1.5
    yaw -= dx * 0.006
    pitch = clamp(pitch + dy * 0.006, -1.15, 1.15)
    lastX = e.clientX
    lastY = e.clientY
    invalidate()
    return
  }
  const hit = hitTest(px, py)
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
    const rect = canvas.getBoundingClientRect()
    const px = e.clientX - rect.left
    const py = e.clientY - rect.top
    canvas.style.cursor = hoverId != null ? 'pointer' : 'grab'
    if (!dragMoved) {
      const hit = hitTest(px, py)
      selectGraphNode(hit)
      if (hit == null) hoverId = null
    }
    invalidate()
  }
}

function onPointerCancel() {
  dragging = false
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
  const rect = e.currentTarget.getBoundingClientRect()
  const hit = hitTest(e.clientX - rect.left, e.clientY - rect.top)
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
  makeStars()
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
  <div class="graph-view">
    <div class="view-head" data-tauri-drag-region>
      <span class="view-title">关系图谱</span>
    </div>
    <div ref="wrapEl" class="graph-canvas-wrap">
      <canvas ref="canvasEl"></canvas>
      <div v-if="!state.graphNodes.length && !state.graphLoading" class="graph-empty">
        <div class="empty-icon"><Icon name="graph" :size="26" /></div>
        <p>还没有笔记可以绘制关系图谱</p>
      </div>
      <div v-if="state.graphLoading" class="graph-loading">加载中…</div>
    </div>
  </div>
</template>
