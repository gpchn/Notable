// 选中集合里如果同时有父笔记和它的子笔记，只保留最顶层的那次删除，
// 否则子笔记会被单独标记成一个新的回收站根。
export function topLevelIds(flat, ids) {
  const parents = new Map(flat.map((n) => [n.id, n.parent_id]))
  const selected = new Set(ids)
  return ids.filter((id) => {
    let parent = parents.get(id)
    while (parent != null) {
      if (selected.has(parent)) return false
      parent = parents.get(parent)
    }
    return true
  })
}
