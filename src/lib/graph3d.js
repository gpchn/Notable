const GOLDEN_ANGLE = Math.PI * (3 - Math.sqrt(5))

export function normalize3(x, y, z) {
  const len = Math.hypot(x, y, z)
  if (!Number.isFinite(len) || len < 1e-9) return { x: 0, y: 0, z: 1 }
  return { x: x / len, y: y / len, z: z / len }
}

export function fibonacciSpherePoint(index, count) {
  const n = Math.max(1, Math.floor(count) || 1)
  const i = Math.max(0, Math.min(n - 1, Math.floor(index) || 0))
  const y = 1 - (2 * (i + 0.5)) / n
  const radius = Math.sqrt(Math.max(0, 1 - y * y))
  const theta = GOLDEN_ANGLE * (i + 0.5)
  return {
    x: Math.cos(theta) * radius,
    y,
    z: Math.sin(theta) * radius
  }
}

function idSeed(id, fallback) {
  if (typeof id === 'number' && Number.isFinite(id)) return Math.abs(Math.floor(id))
  const s = String(id ?? fallback)
  let hash = 0
  for (let i = 0; i < s.length; i++) hash = (hash * 31 + s.charCodeAt(i)) >>> 0
  return hash
}

export function layoutSphereNodes(nodes, edges, previousPositions = new Map(), options = {}) {
  const list = Array.isArray(nodes) ? nodes : []
  const count = list.length
  const previous = previousPositions || new Map()
  const points = list.map((node, i) => {
    const old = previous.get(node.id)
    let pos
    if (
      old &&
      Number.isFinite(old.x) &&
      Number.isFinite(old.y) &&
      Number.isFinite(old.z) &&
      Math.hypot(old.x, old.y, old.z) > 1e-9
    ) {
      pos = normalize3(old.x, old.y, old.z)
    } else {
      pos = fibonacciSpherePoint(i, count)
    }
    return { id: node.id, x: pos.x, y: pos.y, z: pos.z }
  })
  if (count > 1) {
    const index = new Map(points.map((p, i) => [p.id, i]))
    const edgeList = []
    for (const edge of edges || []) {
      if (!edge || edge.source === edge.target) continue
      const ai = index.get(edge.source)
      const bi = index.get(edge.target)
      if (ai == null || bi == null) continue
      edgeList.push({ ai, bi, kind: edge.kind === 'parent' ? 'parent' : 'link' })
    }
    const defaultIterations = Math.min(64, Math.max(28, 16 + Math.round(Math.sqrt(count) * 5)))
    const iterations = Number.isFinite(options.iterations)
      ? Math.max(0, Math.floor(options.iterations))
      : defaultIterations
    const stride = count > 200 ? Math.ceil(count / 160) : 1
    const repulsionScale = 1 + Math.min(0.5, count / 800)
    for (let iter = 0; iter < iterations; iter++) {
      const cooling = 1 - (iter / Math.max(1, iterations)) * 0.5
      for (let i = 0; i < count; i++) {
        const a = points[i]
        for (let j = i + stride; j < count; j += stride) {
          const b = points[j]
          let dx = a.x - b.x
          let dy = a.y - b.y
          let dz = a.z - b.z
          let d2 = dx * dx + dy * dy + dz * dz
          if (d2 < 1e-8) {
            const s1 = (idSeed(a.id, i) % 7) * 0.006 + 0.003
            const s2 = (idSeed(b.id, j) % 5) * 0.006 + 0.003
            dx = s1
            dy = s2
            dz = 0.004
            d2 = dx * dx + dy * dy + dz * dz
          }
          if (d2 < 1) {
            const f = (0.0012 * repulsionScale * cooling) / (d2 + 0.02)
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
      for (const edge of edgeList) {
        const a = points[edge.ai]
        const b = points[edge.bi]
        let dx = b.x - a.x
        let dy = b.y - a.y
        let dz = b.z - a.z
        const d = Math.hypot(dx, dy, dz) || 0.001
        const target = edge.kind === 'parent' ? 0.78 : 0.62
        const factor = (edge.kind === 'parent' ? 0.0075 : 0.016) * cooling
        const f = ((d - target) * factor) / d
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
      for (let i = 0; i < count; i++) {
        const p = points[i]
        const len = Math.hypot(p.x, p.y, p.z)
        if (len > 1e-6) {
          p.x /= len
          p.y /= len
          p.z /= len
        } else {
          const fallback = fibonacciSpherePoint(i, count)
          p.x = fallback.x
          p.y = fallback.y
          p.z = fallback.z
        }
      }
    }
  }
  return points
}

export function projectPoint(
  x,
  y,
  z,
  cx,
  cy,
  baseScale,
  cosY,
  sinY,
  cosP,
  sinP,
  fov = 3.2
) {
  const x1 = x * cosY - z * sinY
  const z1 = x * sinY + z * cosY
  const y1 = y * cosP - z1 * sinP
  const z2 = y * sinP + z1 * cosP
  const persp = fov / (fov - z2)
  const scale = baseScale * persp
  return {
    x: cx + x1 * scale,
    y: cy - y1 * scale,
    depth: z2,
    persp
  }
}

export function hitTestProjected(projected, px, py, padding = 16) {
  let best = null
  let bestDist = Infinity
  for (const p of projected || []) {
    const hitRadius = Math.max(18, p.r + padding)
    const dist = Math.hypot(px - p.x, py - p.y)
    if (dist <= hitRadius && dist < bestDist) {
      best = p.id
      bestDist = dist
    }
  }
  return best
}


