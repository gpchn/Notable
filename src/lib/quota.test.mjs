import test from 'node:test'
import assert from 'node:assert/strict'
import {
  buildQuotaView,
  formatQuotaAmount,
  formatQuotaMoney,
  quotaCurrencySymbol,
  quotaLabel
} from './quota.js'

test('quota currency and money formatting is consistent', () => {
  assert.equal(quotaCurrencySymbol('CNY'), '¥')
  assert.equal(quotaCurrencySymbol('usd'), '$')
  assert.equal(quotaCurrencySymbol('EUR'), '€')
  assert.equal(quotaCurrencySymbol('XYZ'), 'XYZ ')
  assert.equal(formatQuotaAmount('12.3'), '12.30')
  assert.equal(formatQuotaAmount('abc'), 'abc')
  assert.equal(formatQuotaMoney('5.1', 'USD'), '$5.10')
  assert.equal(quotaLabel('notable'), 'Notable AI')
  assert.equal(quotaLabel('unknown'), 'unknown')
})

test('token quota view exposes unified main value, progress, tone and facts', () => {
  const view = buildQuotaView({
    provider: 'notable',
    kind: 'tokens',
    used: 850,
    limit: 1000,
    remaining: 150,
    period: 'day',
    reset_at: 1700000000000,
    checked_at: 1700000000000
  })
  assert.equal(view.kindLabel, '每日额度')
  assert.equal(view.mainLabel, '今日剩余')
  assert.equal(view.mainValue, '150')
  assert.equal(view.mainUnit, 'tokens')
  assert.equal(view.percent, 85)
  assert.equal(view.tone, 'warn')
  assert.deepEqual(
    view.facts.map((f) => [f.label, f.value]),
    [
      ['已用', '850 / 1,000'],
      ['重置', view.facts[1].value]
    ]
  )

  const high = buildQuotaView({
    provider: 'notable',
    kind: 'tokens',
    used: 990,
    limit: 1000,
    remaining: 10,
    period: 'day',
    reset_at: 0,
    checked_at: 0
  })
  assert.equal(high.percent, 99)
  assert.equal(high.tone, 'danger')
  assert.equal(high.facts[1].value, '—')

  const missing = buildQuotaView({
    provider: 'notable',
    kind: 'tokens',
    used: null,
    limit: null,
    remaining: null,
    period: 'day',
    reset_at: null
  })
  assert.equal(missing.mainValue, '—')
  assert.equal(missing.percent, null)
  assert.deepEqual(missing.facts, [])

  const emptyBalance = buildQuotaView({
    provider: 'deepseek',
    kind: 'balance',
    currency: 'CNY',
    balance: null,
    items: []
  })
  assert.equal(emptyBalance.mainValue, '—')
  assert.equal(formatQuotaMoney('-5.5', 'USD'), '-$5.50')
})

test('balance quota view formats currency and structured breakdown', () => {
  const view = buildQuotaView({
    provider: 'openrouter',
    kind: 'balance',
    currency: 'USD',
    balance: '12.5',
    items: [
      { label: '总额度', value: '20.00' },
      { label: '已用', value: '7.50' }
    ],
    checked_at: 1700000000000
  })
  assert.equal(view.kindLabel, '账户余额')
  assert.equal(view.mainLabel, '账户余额')
  assert.equal(view.mainValue, '$12.50')
  assert.equal(view.mainUnit, '')
  assert.equal(view.percent, null)
  assert.equal(view.tone, 'normal')
  assert.deepEqual(
    view.facts.map((f) => [f.label, f.value]),
    [
      ['总额度', '$20.00'],
      ['已用', '$7.50']
    ]
  )
  assert.equal(buildQuotaView(null), null)
})
