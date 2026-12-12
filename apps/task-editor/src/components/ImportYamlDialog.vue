<script setup lang="ts">
import { onBeforeUnmount, onMounted, ref } from 'vue'
import { pushToast } from '../composables/useToast'
import { importConfigYaml, type ImportedTopology } from '../protocol/importer'

const props = defineProps<{
  open: boolean
}>()

const emit = defineEmits<{
  (e: 'close'): void
  (e: 'imported', payload: ImportedTopology): void
}>()

const yamlInput = ref('')
const errorMsg = ref('')
const isDragging = ref(false)

function readFile(file: File) {
  const reader = new FileReader()
  reader.onload = () => {
    yamlInput.value = String(reader.result ?? '')
    errorMsg.value = ''
  }
  reader.readAsText(file, 'utf-8')
}

function handleFileSelect(event: Event) {
  const input = event.target as HTMLInputElement
  const file = input.files?.[0]
  if (file) readFile(file)
  input.value = ''
}

function handleDrop(event: DragEvent) {
  isDragging.value = false
  const file = event.dataTransfer?.files?.[0]
  if (file) readFile(file)
}

function submitImport() {
  errorMsg.value = ''
  if (!yamlInput.value.trim()) {
    errorMsg.value = '请上传或粘贴 config.yaml 内容'
    return
  }
  try {
    const result = importConfigYaml(yamlInput.value)
    emit('imported', result)
    emit('close')
    yamlInput.value = ''
    if (result.warnings.length > 0) {
      pushToast(`导入完成（${result.warnings.length} 条提示）：${result.warnings[0]}`, 'warning', 4000)
    } else {
      pushToast(`已导入 ${result.slaves.length} 个从站`, 'success')
    }
  } catch (err) {
    errorMsg.value = err instanceof Error ? err.message : String(err)
  }
}

function onKeydown(e: KeyboardEvent) {
  if (props.open && e.key === 'Escape') {
    emit('close')
  }
}

onMounted(() => window.addEventListener('keydown', onKeydown))
onBeforeUnmount(() => window.removeEventListener('keydown', onKeydown))
</script>

<template>
  <Teleport to="body">
    <div v-if="open" class="modal-backdrop" @click.self="emit('close')">
      <div class="modal-window">
        <div class="modal-header">
          <h3 class="modal-title">导入 config.yaml</h3>
          <button type="button" class="btn btn-ghost btn-icon" aria-label="关闭" @click="emit('close')">
            <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2">
              <path d="M18 6L6 18M6 6l12 12" />
            </svg>
          </button>
        </div>

        <div class="modal-body import-body">
          <label
            class="drop-zone"
            :class="{ 'is-dragging': isDragging }"
            @dragover.prevent="isDragging = true"
            @dragleave.prevent="isDragging = false"
            @drop.prevent="handleDrop"
          >
            <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8">
              <path d="M21 15v4a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2v-4" />
              <polyline points="17 8 12 3 7 8" />
              <line x1="12" y1="3" x2="12" y2="15" />
            </svg>
            <span>拖放 `.yaml` 文件到此，或点击选择本地文件</span>
            <input type="file" accept=".yaml,.yml,.txt" hidden @change="handleFileSelect" />
          </label>

          <textarea
            v-model="yamlInput"
            rows="14"
            spellcheck="false"
            placeholder="或直接粘贴 config.yaml（支持 !uint8_t / !uint16_t / !uint32_t / !float / !std::string）..."
            class="field-textarea mono"
          />

          <div v-if="errorMsg" class="err-box">{{ errorMsg }}</div>
        </div>

        <div class="modal-footer">
          <button type="button" class="btn" @click="emit('close')">取消</button>
          <button type="button" class="btn btn-primary" @click="submitImport">解析并载入</button>
        </div>
      </div>
    </div>
  </Teleport>
</template>

<style scoped>
.import-body {
  display: flex;
  flex-direction: column;
  gap: 12px;
}

.drop-zone {
  display: flex;
  align-items: center;
  justify-content: center;
  gap: 8px;
  padding: 14px;
  border-radius: var(--radius-sm);
  border: 1px dashed var(--border-strong);
  background: var(--bg-subtle);
  color: var(--ink-secondary);
  font-size: 12.5px;
  cursor: pointer;
  transition: border-color 0.12s ease, background-color 0.12s ease, color 0.12s ease;
}

.drop-zone:hover,
.drop-zone.is-dragging {
  border-color: var(--accent);
  background: var(--accent-soft);
  color: var(--accent);
}

.err-box {
  padding: 8px 10px;
  border-radius: var(--radius-sm);
  border: 1px solid var(--danger-border);
  background: var(--danger-soft);
  color: var(--danger);
  font-size: 12px;
}
</style>
