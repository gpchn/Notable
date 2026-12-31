let mermaidPromise = null
let mermaidSeq = 0

const MERMAID_CONFIG = {
  startOnLoad: false,
  securityLevel: 'strict',
  theme: 'dark',
  fontFamily:
    '"Segoe UI Variable Text", "Segoe UI", "Microsoft YaHei UI", "Microsoft YaHei", system-ui, sans-serif',
  flowchart: { htmlLabels: false, useMaxWidth: true },
  sequence: { useMaxWidth: true },
  themeVariables: {
    darkMode: true,
    background: '#21252b',
    primaryColor: '#2c313a',
    primaryTextColor: '#d7dae0',
    primaryBorderColor: '#4b5263',
    lineColor: '#61afef',
    secondaryColor: '#3a3f4b',
    tertiaryColor: '#282c34',
    textColor: '#abb2bf',
    mainBkg: '#2c313a',
    nodeBorder: '#4b5263',
    clusterBkg: '#21252b',
    clusterBorder: '#3a3f4b',
    edgeLabelBackground: '#282c34',
    actorBkg: '#2c313a',
    actorBorder: '#4b5263',
    actorTextColor: '#d7dae0',
    signalColor: '#abb2bf',
    signalTextColor: '#abb2bf',
    labelBoxBkgColor: '#2c313a',
    labelBoxBorderColor: '#4b5263',
    noteBkgColor: '#2c313a',
    noteBorderColor: '#4b5263',
    noteTextColor: '#abb2bf'
  }
}

function ensureMermaid() {
  if (typeof window !== 'undefined' && window.mermaid) {
    return Promise.resolve(window.mermaid)
  }
  if (mermaidPromise) return mermaidPromise
  mermaidPromise = new Promise((resolve, reject) => {
    let script = document.querySelector(
      'script[src*="/dist/js/mermaid/mermaid.min.js"]'
    )
    if (!script) {
      script = document.createElement('script')
      script.id = 'notableMermaidScript'
      script.src = '/vditor/dist/js/mermaid/mermaid.min.js'
      script.async = true
      document.head.appendChild(script)
    }
    const finish = () => {
      script.removeEventListener('load', finish)
      script.removeEventListener('error', fail)
      if (window.mermaid) resolve(window.mermaid)
      else {
        script.remove()
        reject(new Error('Mermaid 未就绪'))
      }
    }
    const fail = () => {
      script.removeEventListener('load', finish)
      script.removeEventListener('error', fail)
      script.remove()
      reject(new Error('Mermaid 加载失败'))
    }
    script.addEventListener('load', finish)
    script.addEventListener('error', fail)
    if (window.mermaid) finish()
  }).catch((err) => {
    mermaidPromise = null
    throw err
  })
  return mermaidPromise
}

function clamp(value, min, max) {
  return Math.max(min, Math.min(max, value))
}

const TOOL_ICONS = {
  zoomOut: [
    'M11 19a8 8 0 1 0 0-16 8 8 0 0 0 0 16Z',
    'm21 21-4.3-4.3',
    'M8 11h6'
  ],
  zoomIn: [
    'M11 19a8 8 0 1 0 0-16 8 8 0 0 0 0 16Z',
    'm21 21-4.3-4.3',
    'M11 8v6',
    'M8 11h6'
  ],
  reset: ['M3 12a9 9 0 1 0 3-6.7L3 8', 'M3 3v5h5'],
  expand: [
    'M8 3H5a2 2 0 0 0-2 2v3',
    'M21 8V5a2 2 0 0 0-2-2h-3',
    'M3 16v3a2 2 0 0 0 2 2h3',
    'M16 21h3a2 2 0 0 0 2-2v-3'
  ],
  collapse: [
    'M8 3v3a2 2 0 0 1-2 2H3',
    'M21 8h-3a2 2 0 0 1-2-2V3',
    'M3 16h3a2 2 0 0 1 2 2v3',
    'M16 21v-3a2 2 0 0 1 2-2h3'
  ]
}

function iconSvg(name) {
  const paths = TOOL_ICONS[name]
    .map((d) => `<path d="${d}"/>`)
    .join('')
  return `<svg viewBox="0 0 24 24" width="20" height="20" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true" focusable="false">${paths}</svg>`
}

function enhanceDiagram(wrapper, viewport, stage) {
  const svg = stage.querySelector('svg')
  const initialRect = svg?.getBoundingClientRect()
  const baseW = Math.max(1, initialRect?.width || 600)
  const baseH = Math.max(1, initialRect?.height || 400)
  if (svg) {
    svg.style.maxWidth = 'none'
    svg.style.width = `${baseW}px`
    svg.style.height = `${baseH}px`
  }
  const viewportHeight = Math.min(520, Math.max(260, baseH))
  viewport.style.height = `${viewportHeight}px`

  const toolbar = document.createElement('div')
  toolbar.className = 'mermaid-toolbar'
  const buttons = [
    ['zoomOut', '缩小', () => zoomBy(1 / 1.25)],
    ['zoomIn', '放大', () => zoomBy(1.25)],
    ['reset', '重置缩放', () => reset()],
    ['expand', '放大查看', () => toggleFullscreen()]
  ].map(([icon, label, onClick]) => {
    const button = document.createElement('button')
    button.type = 'button'
    button.innerHTML = iconSvg(icon)
    button.title = label
    button.setAttribute('aria-label', label)
    button.addEventListener('click', (event) => {
      event.stopPropagation()
      onClick()
    })
    toolbar.appendChild(button)
    return button
  })

  let scale = 1
  let x = 0
  let y = 0
  let dragging = false
  let startX = 0
  let startY = 0
  let expanded = false

  const apply = () => {
    stage.style.transform = `translate(${x}px, ${y}px)`
  }

  const fitViewport = (maxFit = 12) => {
    const vw = viewport.clientWidth
    const vh = viewport.clientHeight
    if (!vw || !vh) return
    const next = clamp(Math.min(vw / baseW, vh / baseH), 0.25, maxFit)
    scale = next
    if (svg) {
      svg.style.width = `${baseW * next}px`
      svg.style.height = `${baseH * next}px`
    }
    x = Math.max(0, (vw - baseW * next) / 2)
    y = Math.max(0, (vh - baseH * next) / 2)
    apply()
  }

  const zoomAt = (clientX, clientY, nextScale) => {
    const next = clamp(nextScale, 0.25, 12)
    if (Math.abs(next - scale) < 0.0001) return
    const rect = viewport.getBoundingClientRect()
    const mx = clientX - rect.left
    const my = clientY - rect.top
    const ratio = next / scale
    if (svg) {
      svg.style.width = `${baseW * next}px`
      svg.style.height = `${baseH * next}px`
    }
    x = mx - (mx - x) * ratio
    y = my - (my - y) * ratio
    scale = next
    apply()
  }

  const zoomBy = (factor) => {
    const rect = viewport.getBoundingClientRect()
    zoomAt(rect.left + rect.width / 2, rect.top + rect.height / 2, scale * factor)
  }

  const reset = () => {
    fitViewport(expanded ? 12 : 2.5)
  }

  const onKeyDown = (event) => {
    if (!wrapper.isConnected) {
      document.removeEventListener('keydown', onKeyDown)
      return
    }
    if (event.key === 'Escape' && expanded) {
      event.preventDefault()
      toggleFullscreen()
    }
  }

  const positionExpanded = () => {
    const host = wrapper.closest('.ai-msgs')
    if (!host) return
    const rect = host.getBoundingClientRect()
    wrapper.style.top = `${rect.top}px`
    wrapper.style.left = `${rect.left}px`
    wrapper.style.width = `${rect.width}px`
    wrapper.style.height = `${rect.height}px`
  }

  const onResize = () => {
    if (!wrapper.isConnected) {
      window.removeEventListener('resize', onResize)
      return
    }
    if (!expanded) return
    positionExpanded()
    requestAnimationFrame(() => reset())
  }

  const toggleFullscreen = () => {
    expanded = !expanded
    wrapper.classList.toggle('is-expanded', expanded)
    const expandLabel = expanded ? '退出放大查看' : '放大查看'
    buttons[3].innerHTML = iconSvg(expanded ? 'collapse' : 'expand')
    buttons[3].title = expandLabel
    buttons[3].setAttribute('aria-label', expandLabel)
    if (expanded) {
      positionExpanded()
      document.addEventListener('keydown', onKeyDown)
      window.addEventListener('resize', onResize)
    } else {
      wrapper.style.top = ''
      wrapper.style.left = ''
      wrapper.style.width = ''
      wrapper.style.height = ''
      document.removeEventListener('keydown', onKeyDown)
      window.removeEventListener('resize', onResize)
    }
    requestAnimationFrame(() => reset())
  }

  viewport.addEventListener(
    'wheel',
    (event) => {
      event.preventDefault()
      event.stopPropagation()
      const factor = Math.exp(-event.deltaY * 0.0015)
      zoomAt(event.clientX, event.clientY, scale * factor)
    },
    { passive: false }
  )

  viewport.addEventListener('pointerdown', (event) => {
    if (event.button !== 0) return
    event.preventDefault()
    dragging = true
    startX = event.clientX - x
    startY = event.clientY - y
    viewport.classList.add('dragging')
    try {
      viewport.setPointerCapture(event.pointerId)
    } catch {}
  })

  viewport.addEventListener('pointermove', (event) => {
    if (!dragging) return
    x = event.clientX - startX
    y = event.clientY - startY
    apply()
  })

  const stopDrag = (event) => {
    if (!dragging) return
    dragging = false
    viewport.classList.remove('dragging')
    try {
      viewport.releasePointerCapture(event.pointerId)
    } catch {}
  }
  viewport.addEventListener('pointerup', stopDrag)
  viewport.addEventListener('pointercancel', stopDrag)
  viewport.addEventListener('dblclick', reset)

  wrapper.__mermaidCleanup = () => {
    document.removeEventListener('keydown', onKeyDown)
    window.removeEventListener('resize', onResize)
    if (expanded) {
      expanded = false
      wrapper.classList.remove('is-expanded')
      wrapper.style.top = ''
      wrapper.style.left = ''
      wrapper.style.width = ''
      wrapper.style.height = ''
      buttons[3].innerHTML = iconSvg('expand')
      buttons[3].title = '放大查看'
      buttons[3].setAttribute('aria-label', '放大查看')
    }
  }

  wrapper.appendChild(toolbar)
  fitViewport(2.5)
}

export function cleanupMermaidDiagrams(root) {
  if (!root) return
  for (const node of root.querySelectorAll('.mermaid-diagram')) {
    node.__mermaidCleanup?.()
  }
}

export async function renderMermaidDiagrams(root) {
  if (!root) return
  const elements = [...root.querySelectorAll('.language-mermaid')]
  if (!elements.length) return
  let mermaid
  try {
    mermaid = await ensureMermaid()
  } catch {
    return
  }
  if (!root.isConnected) return
  mermaid.initialize(MERMAID_CONFIG)
  await Promise.all(
    elements.map(async (element) => {
      if (element.getAttribute('data-processed') === 'true') return
      const code = (element.textContent || '').trim()
      if (!code) return
      element.setAttribute('data-processed', 'true')
      const id = `notableMermaid${Date.now()}${++mermaidSeq}`
      try {
        const result = await mermaid.render(id, code)
        const target = element.closest('pre') || element
        if (!target.isConnected) return
        const wrapper = document.createElement('div')
        wrapper.className = 'mermaid-diagram'
        const viewport = document.createElement('div')
        viewport.className = 'mermaid-viewport'
        const stage = document.createElement('div')
        stage.className = 'mermaid-stage'
        stage.innerHTML = result.svg
        viewport.appendChild(stage)
        wrapper.appendChild(viewport)
        target.replaceWith(wrapper)
        enhanceDiagram(wrapper, viewport, stage)
      } catch {
        for (const node of document.querySelectorAll(`[id="${id}"], [id="d${id}"]`)) {
          node.remove()
        }
      }
    })
  )
}
