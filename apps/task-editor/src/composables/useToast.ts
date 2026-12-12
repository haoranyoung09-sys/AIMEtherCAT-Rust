import { ref } from 'vue'

export interface ToastItem {
  id: number
  kind: 'info' | 'success' | 'warning' | 'error'
  text: string
}

const toasts = ref<ToastItem[]>([])
let seq = 1

export function pushToast(text: string, kind: ToastItem['kind'] = 'info', durationMs = 2600) {
  const id = seq++
  toasts.value.push({ id, kind, text })
  window.setTimeout(() => {
    toasts.value = toasts.value.filter((t) => t.id !== id)
  }, durationMs)
}

export function dismissToast(id: number) {
  toasts.value = toasts.value.filter((t) => t.id !== id)
}

export function useToasts() {
  return { toasts, pushToast, dismissToast }
}
