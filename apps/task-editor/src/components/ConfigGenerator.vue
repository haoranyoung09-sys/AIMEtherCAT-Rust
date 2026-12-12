<script setup lang="ts">
import { ref } from 'vue'
import hljs from 'highlight.js/lib/core'
import yamlLang from 'highlight.js/lib/languages/yaml'
import { ElMessage } from 'element-plus'
import { CopyDocument, Download, View } from '@element-plus/icons-vue'
import { formatHexDump } from '../protocol/compiler'
import type { CompiledTopologyResult, ExportMode } from '../protocol/types'
import PdoBar from './PdoBar.vue'

hljs.registerLanguage('yaml', yamlLang)

const props = defineProps<{
  compiled: CompiledTopologyResult
  exportMode: ExportMode
}>()

const emit = defineEmits<{
  (e: 'update:exportMode', mode: ExportMode): void
}>()

const showSdoHex = ref<Record<string, boolean>>({})
const showFullYaml = ref(false)

function highlightYaml(code: string): string {
  return hljs.highlight(code, { language: 'yaml' }).value
}

function downloadConfig() {
  const blob = new Blob([props.compiled.fullYaml], { type: 'text/yaml;charset=utf-8' })
  const url = URL.createObjectURL(blob)
  const a = document.createElement('a')
  a.href = url
  a.download = 'config.yaml'
  document.body.appendChild(a)
  a.click()
  document.body.removeChild(a)
  URL.revokeObjectURL(url)
  ElMessage.success('已导出 config.yaml')
}

async function copyText(text: string, label: string) {
  try {
    await navigator.clipboard.writeText(text)
    ElMessage.success(`已复制${label}到剪贴板`)
  } catch {
    ElMessage.error('复制失败，请手动选中复制')
  }
}

function toggleHex(slaveId: string) {
  showSdoHex.value[slaveId] = !showSdoHex.value[slaveId]
}
</script>

<template>
  <div class="gen-root">
    <el-card shadow="never" class="toolbar-card">
      <div class="toolbar-row">
        <div class="mode-group">
          <span class="mode-label">YAML 导出格式：</span>
          <el-radio-group
            :model-value="exportMode"
            size="small"
            @update:model-value="(v: string | number | boolean | undefined) => emit('update:exportMode', v as ExportMode)"
          >
            <el-radio-button value="rust-full">
              AIMEtherCAT-Rust 完整模式（含 interface / module_type）
            </el-radio-button>
            <el-radio-button value="ecat-v2-pure">
              官方 EcatV2_Master 纯净模式（仅 slaves:）
            </el-radio-button>
          </el-radio-group>
        </div>

        <div class="action-buttons">
          <el-button size="small" :icon="View" @click="showFullYaml = !showFullYaml">
            {{ showFullYaml ? '按从站分卡片查看' : '查看完整单文件' }}
          </el-button>
          <el-button
            size="small"
            :icon="CopyDocument"
            @click="copyText(compiled.fullYaml, '完整 YAML')"
          >
            复制全文
          </el-button>
          <el-button type="primary" size="small" :icon="Download" @click="downloadConfig">
            下载 config.yaml
          </el-button>
        </div>
      </div>
    </el-card>

    <div v-if="compiled.diagnostics.length > 0" class="diag-list">
      <el-alert
        v-for="(d, idx) in compiled.diagnostics"
        :key="idx"
        :type="d.level === 'error' ? 'error' : 'warning'"
        :title="`${d.slaveSn ? `[sn${d.slaveSn}${d.appName ? ' · ' + d.appName : ''}] ` : ''}${d.message}`"
        show-icon
        :closable="false"
      />
    </div>

    <el-card v-if="showFullYaml" shadow="never">
      <template #header>
        <div class="card-head">
          <strong>完整 config.yaml（{{ compiled.slaves.length }} 个从站）</strong>
          <el-tag :type="compiled.hasErrors ? 'danger' : 'success'" size="small">
            {{ compiled.hasErrors ? '存在校验错误' : '校验通过 · 可直接运行 ecat-cli validate' }}
          </el-tag>
        </div>
      </template>
      <pre class="code-block"><code class="hljs language-yaml" v-html="highlightYaml(compiled.fullYaml)" /></pre>
    </el-card>

    <template v-else>
      <el-empty
        v-if="compiled.slaves.length === 0"
        description="尚未添加任何从站模块，请先在「Module Settings」中添加模块与任务"
      />

      <el-card
        v-for="s in compiled.slaves"
        :key="s.slaveId"
        shadow="never"
        class="slave-gen-card"
      >
        <template #header>
          <div class="slave-card-head">
            <div class="slave-title-block">
              <span class="slave-main-title">
                Slave {{ s.slaveIndex + 1 }} ·
                <span class="mono">sn{{ s.sn }}</span> ·
                {{ s.moduleSpec.name }}
              </span>
              <div class="slave-badges">
                <el-tag
                  v-if="s.txOverflow || s.rxOverflow"
                  type="danger"
                  effect="dark"
                  size="small"
                >
                  {{ s.txOverflow ? 'TXPDO Overflow' : 'RXPDO Overflow' }}
                </el-tag>
                <el-tag
                  v-else-if="s.diagnostics.some((d) => d.level === 'error')"
                  type="danger"
                  size="small"
                >
                  Error
                </el-tag>
                <el-tag
                  v-else-if="s.diagnostics.some((d) => d.level === 'warning')"
                  type="warning"
                  size="small"
                >
                  Warning
                </el-tag>
                <el-tag v-else type="success" size="small">OK</el-tag>

                <el-tag type="info" effect="plain" size="small" class="mono">
                  sdo_len = {{ s.sdoLen }} B
                </el-tag>
                <el-tag type="info" effect="plain" size="small" class="mono">
                  tasks = {{ s.taskCount }}
                </el-tag>
              </div>
            </div>

            <div class="slave-card-actions">
              <el-button size="small" text @click="toggleHex(s.slaveId)">
                {{ showSdoHex[s.slaveId] ? '隐藏 SDO 字节流' : '查看 SDO 字节流 (dump-sdo)' }}
              </el-button>
              <el-button
                size="small"
                text
                :icon="CopyDocument"
                @click="copyText(s.yamlSnippet, `sn${s.sn} YAML`)"
              >
                复制片段
              </el-button>
            </div>
          </div>
        </template>

        <div class="pdo-bars-grid">
          <PdoBar
            label="TxPDO (Slave → Master)"
            direction-hint="遥测反馈缓冲"
            :used="s.txPdoUsed"
            :limit="s.moduleSpec.txPdoLimit"
            :slices="s.txSlices"
          />
          <PdoBar
            label="RxPDO (Master → Slave)"
            direction-hint="控制指令缓冲"
            :used="s.rxPdoUsed"
            :limit="s.moduleSpec.rxPdoLimit"
            :slices="s.rxSlices"
          />
        </div>

        <div v-if="showSdoHex[s.slaveId]" class="sdo-hex-section">
          <div class="section-caption">
            编译后 SDO arg_buf 十六进制字节流（小端序，与 ecat-cli dump-sdo / EcatV2_Master 逐字节一致，共 {{ s.sdoLen }} B）
          </div>
          <pre class="hex-block">{{ formatHexDump(s.argBuf) }}</pre>
        </div>

        <div class="yaml-section">
          <pre class="code-block"><code class="hljs language-yaml" v-html="highlightYaml(s.yamlSnippet)" /></pre>
        </div>
      </el-card>
    </template>
  </div>
</template>

<style scoped>
.gen-root {
  display: flex;
  flex-direction: column;
  gap: 14px;
}

.toolbar-row {
  display: flex;
  justify-content: space-between;
  align-items: center;
  flex-wrap: wrap;
  gap: 12px;
}

.mode-group {
  display: flex;
  align-items: center;
  flex-wrap: wrap;
  gap: 8px;
}

.mode-label {
  font-size: 13px;
  font-weight: 600;
  color: var(--text-secondary);
}

.action-buttons {
  display: flex;
  align-items: center;
  flex-wrap: wrap;
  gap: 8px;
}

.diag-list {
  display: flex;
  flex-direction: column;
  gap: 8px;
}

.card-head,
.slave-card-head {
  display: flex;
  justify-content: space-between;
  align-items: center;
  flex-wrap: wrap;
  gap: 10px;
}

.slave-title-block {
  display: flex;
  flex-direction: column;
  gap: 6px;
}

.slave-main-title {
  font-size: 14.5px;
  font-weight: 700;
  color: var(--text-primary);
}

.slave-badges {
  display: flex;
  align-items: center;
  flex-wrap: wrap;
  gap: 6px;
}

.slave-card-actions {
  display: flex;
  align-items: center;
  gap: 4px;
}

.pdo-bars-grid {
  display: grid;
  grid-template-columns: repeat(auto-fit, minmax(320px, 1fr));
  gap: 14px 20px;
  margin-bottom: 14px;
  padding: 12px 14px;
  background: var(--bg-subtle);
  border: 1px solid var(--border-color);
  border-radius: 8px;
}

.sdo-hex-section {
  margin-bottom: 14px;
}
</style>
