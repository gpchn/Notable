export function buildGraphEdges(nodes, links, showParents) {
  const ids = new Set(nodes.map((n) => n.id))
  const edges = []
  const explicit = new Set()
  for (const link of links || []) {
    if (link.source === link.target) continue
    if (!ids.has(link.source) || !ids.has(link.target)) continue
    const key = `${link.source}:${link.target}`
    if (explicit.has(key)) continue
    explicit.add(key)
    edges.push({ source: link.source, target: link.target, kind: 'link' })
  }
  if (showParents) {
    for (const node of nodes) {
      const parentId = node.parent_id
      if (parentId == null || parentId === node.id || !ids.has(parentId)) continue
      const k1 = `${parentId}:${node.id}`
      const k2 = `${node.id}:${parentId}`
      if (explicit.has(k1) || explicit.has(k2)) continue
      edges.push({ source: parentId, target: node.id, kind: 'parent' })
    }
  }
  return edges
}

export function computeGraphView({ nodes, links, showParents = true, showIsolated = true }) {
  const allEdges = buildGraphEdges(nodes, links, showParents)
  let visibleNodes = nodes
  let edges = allEdges
  if (!showIsolated) {
    const deg = new Map()
    for (const edge of edges) {
      deg.set(edge.source, (deg.get(edge.source) || 0) + 1)
      deg.set(edge.target, (deg.get(edge.target) || 0) + 1)
    }
    const keep = new Set(visibleNodes.filter((n) => (deg.get(n.id) || 0) > 0).map((n) => n.id))
    visibleNodes = visibleNodes.filter((n) => keep.has(n.id))
    edges = edges.filter((e) => keep.has(e.source) && keep.has(e.target))
  }
  const degrees = new Map()
  for (const edge of edges) {
    degrees.set(edge.source, (degrees.get(edge.source) || 0) + 1)
    degrees.set(edge.target, (degrees.get(edge.target) || 0) + 1)
  }
  return { nodes: visibleNodes, edges, degrees }
}
