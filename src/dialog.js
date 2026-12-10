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
      resolve
    })
  })
}
