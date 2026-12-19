import test from 'node:test'
import assert from 'node:assert/strict'
import {
  fibonacciSpherePoint,
  hitTestProjected,
  layoutSphereNodes,
  normalize3,
  projectPoint
} from './graph3d.js'

const length = (p) => Math.hypot(p.x, p.y, p.z)

test('normalize3 normalizes vectors and falls back for zero/invalid input', () => {
  const n = normalize3(3, 4, 0)
  assert.equal(Math.round(n.x * 10) / 10, 0.6)
  assert.equal(Math.round(n.y * 10) / 10, 0.8)
  assert.equal(n.z, 0)
  assert.deepEqual(normalize3(0, 0, 0), { x: 0, y: 0, z: 1 })
  assert.deepEqual(normalize3(NaN, 1, 0), { x: 0, y: 0, z: 1 })
})

test('fibonacciSpherePoint distributes points on the unit sphere', () => {
  const single = fibonacciSpherePoint(0, 1)
  assert.ok(Math.abs(length(single) - 1) < 1e-9)
  const count = 40
  const seen = new Set()
  for (let i = 0; i < count; i++) {
    const p = fibonacciSpherePoint(i, count)
    assert.ok(Math.abs(length(p) - 1) < 1e-9)
    seen.add(`${p.x.toFixed(3)},${p.y.toFixed(3)},${p.z.toFixed(3)}`)
  }
  assert.equal(seen.size, count)
  const clamped = fibonacciSpherePoint(999, count)
  assert.ok(Math.abs(length(clamped) - 1) < 1e-9)
  assert.ok(Math.abs(length(fibonacciSpherePoint(0, 0)) - 1) < 1e-9)
})

test('layoutSphereNodes keeps positions unit-length, deterministic and warm-started', () => {
  const nodes = [{ id: 1 }, { id: 2 }, { id: 3 }, { id: 4 }]
  const edges = [
    { source: 1, target: 2, kind: 'parent' },
    { source: 2, target: 3, kind: 'link' },
    { source: 1, target: 99, kind: 'link' },
    { source: 1, target: 1, kind: 'link' }
  ]
  const a = layoutSphereNodes(nodes, edges, new Map(), { iterations: 20 })
  const b = layoutSphereNodes(nodes, edges, new Map(), { iterations: 20 })
  assert.deepEqual(a, b)
  assert.equal(a.length, 4)
  for (const p of a) assert.ok(Math.abs(length(p) - 1) < 1e-6)
  assert.deepEqual(
    a.map((p) => p.id),
    [1, 2, 3, 4]
  )

  const previous = new Map([[1, { x: 0, y: 0, z: 5 }]])
  const warm = layoutSphereNodes(nodes, [], previous, { iterations: 0 })
  assert.deepEqual(warm[0], { id: 1, x: 0, y: 0, z: 1 })
  const single = layoutSphereNodes([{ id: 7 }], [], new Map(), { iterations: 0 })
  assert.equal(single.length, 1)
  assert.ok(Math.abs(length(single[0]) - 1) < 1e-9)
  assert.deepEqual(layoutSphereNodes(null, null), [])
  assert.deepEqual(layoutSphereNodes([], []), [])
})

test('layoutSphereNodes separates coincident nodes and supports string ids', () => {
  const nodes = [{ id: 'a' }, { id: 'b' }, { id: 'c' }]
  const previous = new Map([
    ['a', { x: 1, y: 0, z: 0 }],
    ['b', { x: 1, y: 0, z: 0 }],
    ['c', { x: 1, y: 0, z: 0 }]
  ])
  const out = layoutSphereNodes(nodes, [], previous, { iterations: 30 })
  assert.equal(out.length, 3)
  const d = Math.hypot(out[0].x - out[1].x, out[0].y - out[1].y, out[0].z - out[1].z)
  assert.ok(d > 0.01)
  for (const p of out) assert.ok(Math.abs(length(p) - 1) < 1e-6)
})

test('projectPoint applies perspective and rotation', () => {
  const p = projectPoint(0, 0, 0, 100, 80, 50, 1, 0, 1, 0)
  assert.equal(p.x, 100)
  assert.equal(p.y, 80)
  assert.equal(p.depth, 0)
  assert.equal(p.persp, 1)
  const front = projectPoint(0, 0, 1, 100, 80, 50, 1, 0, 1, 0)
  const back = projectPoint(0, 0, -1, 100, 80, 50, 1, 0, 1, 0)
  assert.ok(front.persp > 1)
  assert.ok(back.persp < 1)
  const rotated = projectPoint(1, 0, 0, 0, 0, 10, 0, 1, 1, 0)
  assert.ok(Math.abs(rotated.x) < 1e-9)
  assert.ok(Math.abs(rotated.y) < 1e-9)
  assert.ok(Math.abs(rotated.depth - 1) < 1e-9)
  assert.ok(rotated.persp > 1)
})

test('hitTestProjected finds nodes within padding and ignores far points', () => {
  const projected = [
    { id: 1, x: 10, y: 10, r: 4, depth: 0.5 },
    { id: 2, x: 20, y: 10, r: 4, depth: 0.2 }
  ]
  assert.equal(hitTestProjected(projected, 11, 10), 1)
  assert.equal(hitTestProjected(projected, 20, 11), 2)
  // 点击热区比节点绘制半径更大，方便点选小节点
  assert.equal(hitTestProjected([{ id: 3, x: 0, y: 0, r: 2 }], 17, 0), 3)
  assert.equal(hitTestProjected([{ id: 3, x: 0, y: 0, r: 2 }], 19, 0), null)
  assert.equal(hitTestProjected(projected, 50, 50), null)
  assert.equal(hitTestProjected(null, 0, 0), null)
})
