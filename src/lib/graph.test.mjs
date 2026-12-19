import test from 'node:test'
import assert from 'node:assert/strict'
import { buildGraphEdges, computeGraphView } from './graph.js'

test('buildGraphEdges dedupes explicit links and skips invalid endpoints', () => {
  const nodes = [{ id: 1 }, { id: 2 }, { id: 3 }]
  const edges = buildGraphEdges(
    nodes,
    [
      { source: 1, target: 2 },
      { source: 1, target: 2 },
      { source: 1, target: 1 },
      { source: 1, target: 99 },
      { source: 99, target: 2 },
      { source: 2, target: 3 }
    ],
    false
  )
  assert.deepEqual(edges, [
    { source: 1, target: 2, kind: 'link' },
    { source: 2, target: 3, kind: 'link' }
  ])
  assert.deepEqual(buildGraphEdges(nodes, null, false), [])
})

test('buildGraphEdges adds parent edges unless explicit link exists in either direction', () => {
  const nodes = [
    { id: 1, parent_id: null },
    { id: 2, parent_id: 1 },
    { id: 3, parent_id: 2 },
    { id: 4, parent_id: 99 },
    { id: 5, parent_id: 5 }
  ]
  const edges = buildGraphEdges(
    nodes,
    [
      { source: 2, target: 1 },
      { source: 2, target: 3 }
    ],
    true
  )
  assert.deepEqual(
    edges.map((e) => `${e.kind}:${e.source}->${e.target}`),
    ['link:2->1', 'link:2->3']
  )
  const plain = buildGraphEdges(
    [{ id: 1 }, { id: 2, parent_id: 1 }, { id: 3, parent_id: 2 }],
    [],
    true
  )
  assert.deepEqual(plain, [
    { source: 1, target: 2, kind: 'parent' },
    { source: 2, target: 3, kind: 'parent' }
  ])
})

test('computeGraphView filters isolated nodes and recomputes degrees', () => {
  const nodes = [{ id: 1 }, { id: 2, parent_id: 1 }, { id: 3 }, { id: 4, parent_id: 1 }]
  const links = [{ source: 1, target: 3 }]
  const all = computeGraphView({ nodes, links, showParents: true, showIsolated: true })
  assert.equal(all.nodes.length, 4)
  assert.equal(all.edges.length, 3)
  assert.equal(all.degrees.get(1), 3)
  assert.equal(all.degrees.get(2), 1)

  const connected = computeGraphView({ nodes, links, showParents: true, showIsolated: false })
  assert.deepEqual(
    connected.nodes.map((n) => n.id),
    [1, 2, 3, 4]
  )
  assert.equal(connected.edges.length, 3)

  const noParents = computeGraphView({ nodes, links, showParents: false, showIsolated: false })
  assert.deepEqual(
    noParents.nodes.map((n) => n.id).sort(),
    [1, 3]
  )
  assert.equal(noParents.edges.length, 1)
  assert.equal(noParents.degrees.get(1), 1)
  assert.equal(noParents.degrees.get(3), 1)
  assert.equal(noParents.degrees.get(2), undefined)
})

test('computeGraphView handles empty graph and default options', () => {
  const empty = computeGraphView({ nodes: [], links: [] })
  assert.deepEqual(empty.nodes, [])
  assert.deepEqual(empty.edges, [])
  assert.equal(empty.degrees.size, 0)
  const single = computeGraphView({
    nodes: [{ id: 1, parent_id: null }],
    links: [],
    showIsolated: false
  })
  assert.deepEqual(single.nodes, [])
  assert.deepEqual(single.edges, [])
})
