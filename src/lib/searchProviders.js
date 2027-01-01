export const SEARCH_PROVIDERS = [
  { id: 'bing', name: 'Bing RSS（内置，无需 Key）', requiresKey: false, needsUrl: false },
  { id: 'exa', name: 'Exa', requiresKey: true, needsUrl: false },
  { id: 'tavily', name: 'Tavily', requiresKey: true, needsUrl: false },
  { id: 'brave', name: 'Brave Search', requiresKey: true, needsUrl: false },
  { id: 'serper', name: 'Serper (Google)', requiresKey: true, needsUrl: false },
  { id: 'searxng', name: 'SearXNG（自建）', requiresKey: false, needsUrl: true }
]

export const findSearchProvider = (id) =>
  SEARCH_PROVIDERS.find((p) => p.id === id) || SEARCH_PROVIDERS[0]
