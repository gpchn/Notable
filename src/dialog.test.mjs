import test from 'node:test'
import assert from 'node:assert/strict'
import {
  dialog,
  confirmDialog,
  alertDialog,
  promptDialog,
  choiceDialog,
  saveChoiceDialog
} from './dialog.js'

test('confirmDialog: defaults and resolve', async () => {
  const p = confirmDialog({ title: '确认' })
  assert.equal(dialog.open, true)
  assert.equal(dialog.mode, 'confirm')
  assert.equal(dialog.title, '确认')
  assert.equal(dialog.message, '')
  assert.equal(dialog.confirmText, '确定')
  assert.equal(dialog.danger, false)
  assert.equal(dialog.choices, null)
  dialog.resolve(true)
  assert.equal(await p, true)
})

test('confirmDialog: custom danger resets previous fields', async () => {
  dialog.danger = true
  const p = confirmDialog({ title: '删除', message: 'msg', confirmText: '删除', danger: true })
  assert.equal(dialog.danger, true)
  assert.equal(dialog.confirmText, '删除')
  dialog.resolve(false)
  assert.equal(await p, false)
})

test('alertDialog: defaults and resets state', async () => {
  const p = alertDialog({ title: '错误', message: 'boom' })
  assert.equal(dialog.mode, 'alert')
  assert.equal(dialog.confirmText, '知道了')
  assert.equal(dialog.danger, false)
  assert.equal(dialog.message, 'boom')
  assert.equal(dialog.value, '')
  assert.equal(dialog.placeholder, '')
  assert.equal(dialog.choices, null)
  dialog.resolve(true)
  assert.equal(await p, true)
})

test('promptDialog: values and placeholder', async () => {
  const p = promptDialog({ title: '新建', value: '默认', placeholder: '名称' })
  assert.equal(dialog.mode, 'prompt')
  assert.equal(dialog.value, '默认')
  assert.equal(dialog.placeholder, '名称')
  assert.equal(dialog.confirmText, '确定')
  assert.equal(dialog.danger, false)
  dialog.resolve('新名称')
  assert.equal(await p, '新名称')
})

test('choiceDialog and saveChoiceDialog: choices and result', async () => {
  const choices = [
    { value: 'a', label: 'A', class: 'primary' },
    { value: 'b', label: 'B' }
  ]
  const p = choiceDialog({ title: '选', message: 'm', choices })
  assert.equal(dialog.mode, 'choice')
  assert.equal(dialog.confirmText, '')
  assert.deepEqual(dialog.choices, choices)
  dialog.resolve('a')
  assert.equal(await p, 'a')

  const save = saveChoiceDialog()
  assert.equal(dialog.title, '未保存的修改')
  assert.equal(dialog.message, '这篇笔记有未保存的修改。')
  assert.deepEqual(
    dialog.choices.map((c) => c.value),
    ['save', 'discard', 'cancel']
  )
  assert.deepEqual(
    dialog.choices.map((c) => c.class),
    ['primary', 'danger', undefined]
  )
  dialog.resolve('discard')
  assert.equal(await save, 'discard')
})

test('opening a new dialog settles the previous one instead of hanging', async () => {
  const alert = alertDialog({ title: '保存失败', message: 'boom' })
  const choice = saveChoiceDialog()
  assert.equal(await alert, true)
  assert.equal(dialog.title, '未保存的修改')
  const next = confirmDialog({ title: '确认' })
  assert.equal(await choice, null)
  assert.equal(dialog.title, '确认')
  dialog.resolve(true)
  assert.equal(await next, true)
})
