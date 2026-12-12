<script setup lang="ts">
import { ref } from 'vue'
import { ElMessage } from 'element-plus'
import { Upload } from '@element-plus/icons-vue'
import { importConfigYaml, type ImportedTopology } from '../protocol/importer'

const visible = defineModel<boolean>({ required: true })

const emit = defineEmits<{
  (e: 'imported', payload: ImportedTopology): void
}>()

const yamlInput = ref('')
const errorMsg = ref('')

function handleFileSelect(event: Event) {
  const input = event.target as HTMLInputElement
  const file = input.files?.[0]
  if (!file) return
  const reader = new FileReader()
  reader.onload = () => {
    yamlInput.value = String(reader.result ?? '')
    errorMsg.value = ''
  }
  reader.readAsText(file, 'utf-8')
  input.value = ''
}

function submitImport() {
  errorMsg.value = ''
  if (!yamlInput.value.trim()) {
    errorMsg.value = '请先上传或粘贴 config.yaml 内容'
    return
  }
  try {
    const result = importConfigYaml(yamlInput.value)
    emit('imported', result)
    visible.value = false
    yamlInput.value = ''
    if (result.warnings.length > 0) {
      ElMessage.warning(`导入完成（含 ${result.warnings.length} 条提示）：${result.warnings[0]}`)
    } else {
      ElMessage.success(`成功导入 ${result.slaves.length} 个从站配置`)
    }
  } catch (err) {
    errorMsg.value = err instanceof Error ? err.message : String(err)
  }
}
</script>

<template>
  <el-dialog
    v-model="visible"
    title="导入已有 config.yaml（支持官方 TaskEditor & AIMEtherCAT-Rust）"
    width="680px"
    destroy-on-close
  >
    <div class="import-body">
      <div class="upload-bar">
        <label class="file-btn">
          <el-icon><Upload /></el-icon>
          <span>选择本地 .yaml / .yml 文件</span>
          <input type="file" accept=".yaml,.yml,.txt" hidden @change="handleFileSelect" />
        </label>
        <span class="hint">完整支持 !uint8_t / !uint16_t / !uint32_t / !float / !std::string 标签</span>
      </div>

      <el-input
        v-model="yamlInput"
        type="textarea"
        :rows="14"
        placeholder="或直接在此粘贴 config.yaml 内容..."
        class="mono-textarea"
      />

      <el-alert v-if="errorMsg" :title="errorMsg" type="error" show-icon :closable="false" />
    </div>

    <template #footer>
      <el-button @click="visible = false">取消</el-button>
      <el-button type="primary" @click="submitImport">解析并载入编辑器</el-button>
    </template>
  </el-dialog>
</template>

<style scoped>
.import-body {
  display: flex;
  flex-direction: column;
  gap: 12px;
}

.upload-bar {
  display: flex;
  align-items: center;
  flex-wrap: wrap;
  gap: 12px;
}

.file-btn {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  padding: 7px 14px;
  border-radius: 6px;
  border: 1px solid #cbd5e1;
  background: #f8fafc;
  color: var(--text-primary);
  font-size: 13px;
  font-weight: 500;
  cursor: pointer;
  transition: all 0.15s ease;
}

.file-btn:hover {
  border-color: var(--accent-blue);
  color: var(--accent-blue);
  background: #eff6ff;
}

.hint {
  font-size: 12px;
  color: var(--text-muted);
}

.mono-textarea :deep(textarea) {
  font-family: var(--mono-font);
  font-size: 12.5px;
  line-height: 1.5;
}
</style>
