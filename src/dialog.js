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

function open(fields) {
  return new Promise((resolve) => {
    if (dialog.open && dialog.resolve) {
      const prev = dialog.resolve
      dialog.open = false
      dialog.resolve = null
      // 后开的弹窗先结束旧弹窗，避免旧 Promise 永远挂起。
      prev(dialog.choices ? null : dialog.mode === 'alert' ? true : false)
    }
    Object.assign(
      dialog,
      {
        open: true,
        mode: 'confirm',
        title: '',
        message: '',
        value: '',
        placeholder: '',
        confirmText: '确定',
        danger: false,
        choices: null
      },
      fields,
      { resolve }
    )
  })
}

export function cancelDialog() {
  if (!dialog.open || !dialog.resolve) return
  const resolve = dialog.resolve
  const value = dialog.choices ? null : dialog.mode === 'alert' ? true : false
  dialog.open = false
  dialog.resolve = null
  resolve(value)
}

export const confirmDialog = ({ title, message = '', confirmText = '确定', danger = false }) =>
  open({ mode: 'confirm', title, message, confirmText, danger })

export const alertDialog = ({ title, message = '', confirmText = '知道了' }) =>
  open({ mode: 'alert', title, message, confirmText })

export const promptDialog = ({
  title,
  message = '',
  value = '',
  placeholder = '',
  confirmText = '确定'
}) => open({ mode: 'prompt', title, message, value, placeholder, confirmText })

export const choiceDialog = ({ title, message = '', choices }) =>
  open({ mode: 'choice', title, message, confirmText: '', choices })

export const saveChoiceDialog = () =>
  choiceDialog({
    title: '未保存的修改',
    message: '这篇笔记有未保存的修改。',
    choices: [
      { value: 'save', label: '保存并关闭', class: 'primary' },
      { value: 'discard', label: '不保存', class: 'danger' },
      { value: 'cancel', label: '取消' }
    ]
  })
