<script setup lang="ts">
import { computed, ref, watch } from 'vue'

const props = withDefaults(
  defineProps<{
    modelValue: number
    minDigits?: number
    disabled?: boolean
    placeholder?: string
  }>(),
  {
    minDigits: 3,
    disabled: false,
    placeholder: '0x200',
  },
)

const emit = defineEmits<{
  (e: 'update:modelValue', value: number): void
}>()

const formatHex = (n: number) =>
  `0x${Math.max(0, Math.floor(n || 0))
    .toString(16)
    .toUpperCase()
    .padStart(props.minDigits, '0')}`

const text = ref(formatHex(props.modelValue))
const isFocused = ref(false)

watch(
  () => props.modelValue,
  (val) => {
    if (!isFocused.value) {
      text.value = formatHex(val)
    }
  },
)

const isValid = computed(() => {
  const s = text.value.trim()
  if (/^0x[0-9a-fA-F]+$/.test(s)) return true
  if (/^\d+$/.test(s)) return true
  return false
})

function onInput(val: string) {
  text.value = val
  const s = val.trim()
  if (/^0x[0-9a-fA-F]+$/.test(s)) {
    emit('update:modelValue', Number.parseInt(s.slice(2), 16))
  } else if (/^\d+$/.test(s)) {
    emit('update:modelValue', Number.parseInt(s, 10))
  }
}

function onBlur() {
  isFocused.value = false
  text.value = formatHex(props.modelValue)
}
</script>

<template>
  <el-input
    :model-value="text"
    :disabled="disabled"
    :placeholder="placeholder"
    class="hex-input"
    :class="{ 'is-invalid': !isValid }"
    @focus="isFocused = true"
    @input="onInput"
    @blur="onBlur"
  />
</template>

<style scoped>
.hex-input :deep(.el-input__inner) {
  font-family: var(--mono-font);
}

.hex-input.is-invalid :deep(.el-input__wrapper) {
  box-shadow: 0 0 0 1px #ef4444 inset;
}
</style>
