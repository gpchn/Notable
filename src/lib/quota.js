export const QUOTA_PROVIDERS = ['notable', 'deepseek', 'moonshot', 'openrouter']

export const QUOTA_LABELS = {
  notable: 'Notable AI',
  deepseek: 'DeepSeek',
  moonshot: 'Kimi / Moonshot',
  openrouter: 'OpenRouter'
}

export const quotaLabel = (id) => QUOTA_LABELS[id] || id

const isFiniteNumber = (value) =>
  value !== null && value !== undefined && value !== '' && Number.isFinite(Number(value))

export const formatQuotaNumber = (value) =>
  isFiniteNumber(value) ? Number(value).toLocaleString('zh-CN') : '—'

export const formatQuotaAmount = (value) => {
  if (value === null || value === undefined || value === '') return '—'
  const n = Number(value)
  if (!Number.isFinite(n)) return String(value)
  return Math.abs(n).toLocaleString('zh-CN', {
    minimumFractionDigits: 2,
    maximumFractionDigits: 2
  })
}

export const quotaCurrencySymbol = (currency) => {
  const code = String(currency || '').toUpperCase()
  if (code === 'CNY' || code === 'RMB') return '¥'
  if (code === 'USD') return '$'
  if (code === 'EUR') return '€'
  if (code === 'GBP') return '£'
  if (code === 'JPY') return '¥'
  return code ? `${code} ` : ''
}

export const formatQuotaMoney = (value, currency) => {
  if (!isFiniteNumber(value)) return '—'
  const n = Number(value)
  return `${n < 0 ? '-' : ''}${quotaCurrencySymbol(currency)}${formatQuotaAmount(n)}`
}

export const formatQuotaTime = (ms) => {
  const time = Number(ms)
  if (!Number.isFinite(time) || time <= 0) return '—'
  return new Date(time).toLocaleString('zh-CN', {
    month: '2-digit',
    day: '2-digit',
    hour: '2-digit',
    minute: '2-digit',
    hour12: false
  })
}

export function buildQuotaView(quota) {
  if (!quota) return null
  if (quota.kind === 'tokens') {
    const hasUsed = isFiniteNumber(quota.used)
    const hasLimit = isFiniteNumber(quota.limit)
    const hasRemaining = isFiniteNumber(quota.remaining)
    const used = hasUsed ? Number(quota.used) : 0
    const limit = hasLimit ? Number(quota.limit) : 0
    const percent =
      hasUsed && hasLimit && limit > 0
        ? Math.min(100, Math.max(0, Math.round((used / limit) * 100)))
        : null
    const tone = percent === null ? 'normal' : percent >= 95 ? 'danger' : percent >= 80 ? 'warn' : 'normal'
    const facts = []
    if (hasUsed || hasLimit) {
      facts.push({
        label: '已用',
        value: `${formatQuotaNumber(quota.used)} / ${formatQuotaNumber(quota.limit)}`
      })
    }
    if (quota.reset_at !== null && quota.reset_at !== undefined) {
      facts.push({ label: '重置', value: formatQuotaTime(quota.reset_at) })
    }
    return {
      kindLabel: '每日额度',
      mainLabel: quota.period === 'day' ? '今日剩余' : '剩余额度',
      mainValue: hasRemaining ? formatQuotaNumber(quota.remaining) : '—',
      mainUnit: 'tokens',
      percent,
      tone,
      facts
    }
  }
  return {
    kindLabel: '账户余额',
    mainLabel: '账户余额',
    mainValue: formatQuotaMoney(quota.balance, quota.currency),
    mainUnit: '',
    percent: null,
    tone: 'normal',
    facts: (quota.items || []).map((item) => ({
      label: item.label,
      value: formatQuotaMoney(item.value, quota.currency)
    }))
  }
}
