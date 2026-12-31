let vditorPromise = null

export function loadVditor() {
  if (!vditorPromise) {
    vditorPromise = Promise.all([
      import('vditor'),
      import('vditor/dist/index.css')
    ])
      .then(([mod]) => mod.default)
      .catch((err) => {
        vditorPromise = null
        throw err
      })
  }
  return vditorPromise
}
