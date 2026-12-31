export const ASSISTANT_TOOLS = [
  {
    type: 'function',
    function: {
      name: 'list_notes',
      description: '列出应用内所有活跃笔记的 ID、标题和父笔记 ID',
      parameters: { type: 'object', properties: {}, additionalProperties: false }
    }
  },
  {
    type: 'function',
    function: {
      name: 'search_notes',
      description: '按关键词搜索应用内笔记（标题和正文），返回匹配的笔记 ID、标题和片段',
      parameters: {
        type: 'object',
        properties: { query: { type: 'string', description: '搜索关键词' } },
        required: ['query'],
        additionalProperties: false
      }
    }
  },
  {
    type: 'function',
    function: {
      name: 'read_note',
      description: '读取指定笔记的标题、正文和直接子笔记列表',
      parameters: {
        type: 'object',
        properties: { note_id: { type: 'integer', description: '笔记 ID' } },
        required: ['note_id'],
        additionalProperties: false
      }
    }
  },
  {
    type: 'function',
    function: {
      name: 'web_search',
      description:
        '联网搜索网页，获取可靠资料、摘要、来源链接和 citation 引用编号；引用时请使用该编号 [citation]',
      parameters: {
        type: 'object',
        properties: { query: { type: 'string', description: '搜索关键词或问题' } },
        required: ['query'],
        additionalProperties: false
      }
    }
  },
  {
    type: 'function',
    function: {
      name: 'image_search',
      description:
        '联网搜索可用图片，返回真实图片 URL、缩略图 URL 和标题；配图时必须调用此工具并使用返回的真实 URL，禁止留空链接或编造图片地址',
      parameters: {
        type: 'object',
        properties: { query: { type: 'string', description: '图片搜索关键词' } },
        required: ['query'],
        additionalProperties: false
      }
    }
  },
  {
    type: 'function',
    function: {
      name: 'list_boards',
      description: '列出所有看板的 ID 和名称',
      parameters: { type: 'object', properties: {}, additionalProperties: false }
    }
  },
  {
    type: 'function',
    function: {
      name: 'get_board',
      description: '读取看板的列和卡片；不传 board_id 时返回所有看板',
      parameters: {
        type: 'object',
        properties: { board_id: { type: 'integer', description: '看板 ID，可省略' } },
        additionalProperties: false
      }
    }
  },
  {
    type: 'function',
    function: {
      name: 'create_board',
      description: '新建一个看板（执行前需用户确认）',
      parameters: {
        type: 'object',
        properties: { name: { type: 'string', description: '看板名称' } },
        required: ['name'],
        additionalProperties: false
      }
    }
  },
  {
    type: 'function',
    function: {
      name: 'rename_board',
      description: '重命名看板（执行前需用户确认）',
      parameters: {
        type: 'object',
        properties: {
          board_id: { type: 'integer' },
          name: { type: 'string', description: '新看板名称' }
        },
        required: ['board_id', 'name'],
        additionalProperties: false
      }
    }
  },
  {
    type: 'function',
    function: {
      name: 'delete_board',
      description:
        '删除看板及其所有列和卡片（执行前需用户确认）；看板中卡片对应的笔记会一起移入回收站',
      parameters: {
        type: 'object',
        properties: { board_id: { type: 'integer' } },
        required: ['board_id'],
        additionalProperties: false
      }
    }
  },
  {
    type: 'function',
    function: {
      name: 'create_column',
      description: '在看板中新建列（执行前需用户确认）',
      parameters: {
        type: 'object',
        properties: {
          board_id: { type: 'integer' },
          name: { type: 'string', description: '列名称' }
        },
        required: ['board_id', 'name'],
        additionalProperties: false
      }
    }
  },
  {
    type: 'function',
    function: {
      name: 'rename_column',
      description: '重命名看板列（执行前需用户确认）',
      parameters: {
        type: 'object',
        properties: {
          column_id: { type: 'integer' },
          name: { type: 'string', description: '新列名称' }
        },
        required: ['column_id', 'name'],
        additionalProperties: false
      }
    }
  },
  {
    type: 'function',
    function: {
      name: 'delete_column',
      description:
        '删除看板列及其卡片（执行前需用户确认）；列中卡片对应的笔记会一起移入回收站',
      parameters: {
        type: 'object',
        properties: { column_id: { type: 'integer' } },
        required: ['column_id'],
        additionalProperties: false
      }
    }
  },
  {
    type: 'function',
    function: {
      name: 'create_card',
      description: '把已有笔记添加为看板列的卡片（执行前需用户确认）',
      parameters: {
        type: 'object',
        properties: {
          column_id: { type: 'integer' },
          note_id: { type: 'integer', description: '要添加的笔记 ID' }
        },
        required: ['column_id', 'note_id'],
        additionalProperties: false
      }
    }
  },
  {
    type: 'function',
    function: {
      name: 'delete_card',
      description:
        '从看板移除一张卡片（执行前需用户确认）；不会删除笔记本身，看板专属笔记会回到普通笔记树',
      parameters: {
        type: 'object',
        properties: { card_id: { type: 'integer' } },
        required: ['card_id'],
        additionalProperties: false
      }
    }
  },
  {
    type: 'function',
    function: {
      name: 'create_note',
      description: '新建一篇应用内笔记（执行前需用户确认）；可指定父笔记',
      parameters: {
        type: 'object',
        properties: {
          title: { type: 'string', description: '笔记标题，自然简短、具体，不要正式模板' },
          content: { type: 'string', description: '笔记正文（Markdown）' },
          parent_id: { type: 'integer', description: '可选，父笔记 ID' }
        },
        required: ['title', 'content'],
        additionalProperties: false
      }
    }
  },
  {
    type: 'function',
    function: {
      name: 'append_note',
      description: '向指定笔记末尾追加内容（执行前需用户确认）',
      parameters: {
        type: 'object',
        properties: {
          note_id: { type: 'integer', description: '目标笔记 ID' },
          content: { type: 'string', description: '要追加的 Markdown 内容' }
        },
        required: ['note_id', 'content'],
        additionalProperties: false
      }
    }
  },
  {
    type: 'function',
    function: {
      name: 'overwrite_note',
      description: '修改指定笔记的标题或覆盖正文（执行前需用户确认）；content 和 title 至少提供一个',
      parameters: {
        type: 'object',
        properties: {
          note_id: { type: 'integer', description: '目标笔记 ID' },
          title: { type: 'string', description: '可选，新标题，自然简短、具体，不要正式模板' },
          content: { type: 'string', description: '可选，新正文' }
        },
        required: ['note_id'],
        additionalProperties: false
      }
    }
  },
  {
    type: 'function',
    function: {
      name: 'move_card',
      description: '移动看板卡片到指定列（执行前需用户确认）',
      parameters: {
        type: 'object',
        properties: {
          card_id: { type: 'integer', description: '卡片 ID' },
          column_id: { type: 'integer', description: '目标列 ID' },
          before_card_id: { type: 'integer', description: '可选，插到该卡片之前' }
        },
        required: ['card_id', 'column_id'],
        additionalProperties: false
      }
    }
  }
]

export const MUTATING_TOOLS = new Set([
  'create_note',
  'append_note',
  'overwrite_note',
  'move_card',
  'create_board',
  'rename_board',
  'delete_board',
  'create_column',
  'rename_column',
  'delete_column',
  'create_card',
  'delete_card'
])

export function parseToolArgs(raw) {
  try {
    const value = JSON.parse(raw || '{}')
    return value && typeof value === 'object' && !Array.isArray(value) ? value : null
  } catch {
    return null
  }
}

export function previewText(text, max = 900) {
  const s = String(text ?? '')
  return s.length > max ? `${s.slice(0, max)}…` : s
}

export function isImageRequest(text) {
  const q = String(text || '').trim()
  if (!q) return false
  if (/(不要图片|不用图片|不要配图|不用配图|去掉图片|删除图片|别配图)/.test(q)) return false
  return /(配图|插图|配.*张图|添加.*图|加.*图|找.*图|搜.*图|搜索.*图|放.*图|插.*图|补.*图|生成.*图|来.*图|弄.*图)/.test(
    q
  )
}

export function isWritingRequest(text) {
  const q = String(text || '').trim()
  if (!q) return false
  if (/(不要保存|不用保存|只给我看|先别保存|别写入|不要写入|只输出|只回复)/.test(q)) return false
  if (/(润色|改写|扩写|续写|重写|缩写|仿写)/.test(q)) return true
  if (/(翻译成|翻译一下|帮我翻译|把.*翻译)/.test(q)) return true
  if (
    /(写一篇|写篇|写个|写一份|写一封|写一段|写一个|写点|写些|撰写|起草|帮我写|请写|生成一篇|生成.*(?:文章|文稿|作文|总结|报告|邮件|论文|计划|方案|大纲|故事|散文|诗|稿|文案)|创作|整理成|总结成|整理一下|总结一下|概括一下|提炼一下)/.test(
      q
    )
  ) {
    return true
  }
  return (
    /(写|撰写|起草|创作|生成)/.test(q) &&
    /(文章|文稿|作文|文字|文案|笔记|总结|报告|邮件|论文|计划|方案|大纲|故事|散文|诗|稿|评论|介绍|段落|内容|短文|周报|日报|简历|演讲稿|发言稿|小说|通知|邀请函|感谢信|摘要)/.test(
      q
    )
  )
}

export function hasInvalidImageMarkdown(text) {
  const s = String(text || '')
  if (/!\[[^\]]*\]\(\s*\)/.test(s)) return true
  return /!\[[^\]]*\]\(\s*(?:待填|待补充|待定|placeholder|图片链接|链接|url|URL|\.\.\.|…)\s*\)/.test(s)
}
