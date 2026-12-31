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
      if (window.mermaid) resolve(window.mermaid)
      else reject(new Error('Mermaid 未就绪'))
    }
    script.addEventListener('load', finish)
    script.addEventListener('error', () => reject(new Error('Mermaid 加载失败')))
    if (window.mermaid) finish()
  }).catch((err) => {
    mermaidPromise = null
    throw err
  })
  return mermaidPromise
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
        wrapper.innerHTML = result.svg
        target.replaceWith(wrapper)
      } catch {
        for (const node of document.querySelectorAll(`[id="${id}"], [id="d${id}"]`)) {
          node.remove()
        }
      }
    })
  )
}
