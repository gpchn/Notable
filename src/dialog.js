import { reactive } from 'vue'

export const dialog = reactive({
  open: false,
  mode: 'confirm',
  title: '',
  message: '',
  value: '',
  placeholder: '',
  confirmText: '确定',
  danger: false,
  choices: null,
  resolve: null
})

export function confirmDialog({ title, message = '', confirmText = '确定', danger = false }) {
  return new Promise((resolve) => {
    Object.assign(dialog, {
      open: true,
      mode: 'confirm',
      title,
      message,
      value: '',
      placeholder: '',
      confirmText,
      danger,
      choices: null,
      resolve
    })
  })
}

export function alertDialog({ title, message = '', confirmText = '知道了' }) {
  return new Promise((resolve) => {
    Object.assign(dialog, {
      open: true,
      mode: 'alert',
      title,
      message,
      value: '',
      placeholder: '',
      confirmText,
      danger: false,
      choices: null,
      resolve
    })
  })
}

export function promptDialog({
  title,
  message = '',
  value = '',
  placeholder = '',
  confirmText = '确定'
}) {
  return new Promise((resolve) => {
    Object.assign(dialog, {
      open: true,
      mode: 'prompt',
      title,
      message,
      value,
      placeholder,
      confirmText,
      danger: false,
      choices: null,
      resolve
    })
  })
}

export function choiceDialog({ title, message = '', choices }) {
  return new Promise((resolve) => {
    Object.assign(dialog, {
      open: true,
      mode: 'choice',
      title,
      message,
      value: '',
      placeholder: '',
      confirmText: '',
      danger: false,
      choices,
      resolve
    })
  })
}

export function saveChoiceDialog() {
  return choiceDialog({
    title: '未保存的修改',
    message: '这篇笔记有未保存的修改。',
    choices: [
      { value: 'save', label: '保存并关闭', class: 'primary' },
      { value: 'discard', label: '不保存', class: 'danger' },
      { value: 'cancel', label: '取消' }
    ]
  })
}
