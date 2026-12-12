<script setup lang="ts">
import { computed, ref, watch } from 'vue'
import hljs from 'highlight.js/lib/core'
import yamlLang from 'highlight.js/lib/languages/yaml'
import { pushToast } from '../composables/useToast'
import { TASK_CATALOG } from '../protocol/catalog'
import { formatHexDump } from '../protocol/compiler'
import type { CompiledTopologyResult, ExportMode } from '../protocol/types'

hljs.registerLanguage('yaml', yamlLang)

export type OutputTab = 'yaml' | 'sdo' | 'diagnostics'

const props = defineProps<{
  compiled: CompiledTopologyResult
  exportMode: ExportMode
  activeTab: OutputTab
  selectedSlaveId: string | null
  selectedTaskId: string | null
}>()

const emit = defineEmits<{
  (e: 'update:exportMode', mode: ExportMode): void
  (e: 'update:activeTab', tab: OutputTab): void
  (e: 'jumpTo', slaveId: string | undefined, taskId?: string): void
  (e: 'download'): void
}>()

const yamlScope = ref<'full' | 'slave'>('full')
const sdoSlaveId = ref<string | null>(null)
const hoveredSdoRange = ref<{ start: number; end: number } | null>(null)

watch(
  () => [props.selectedSlaveId, props.compiled.slaves.length] as const,
  ([selId]) => {
    if (selId && props.compiled.slaves.some((s) => s.slaveId === selId)) {
      sdoSlaveId.value = selId
    } else if (!sdoSlaveId.value || !props.compiled.slaves.some((s) => s.slaveId === sdoSlaveId.value)) {
      sdoSlaveId.value = props.compiled.slaves[0]?.slaveId ?? null
    }
    if (!selId) {
      yamlScope.value = 'full'
    }
  },
  { immediate: true },
)

const activeCompiledSlave = computed(() => {
  if (!sdoSlaveId.value) return props.compiled.slaves[0] ?? null
  return props.compiled.slaves.find((s) => s.slaveId === sdoSlaveId.value) ?? props.compiled.slaves[0] ?? null
})

const displayedYaml = computed(() => {
  if (yamlScope.value === 'slave' && props.selectedSlaveId) {
    const cs = props.compiled.slaves.find((s) => s.slaveId === props.selectedSlaveId)
    if (cs) return cs.yamlSnippet
  }
  return props.compiled.fullYaml
})

const highlightedLines = computed(() => {
  const trimmed = displayedYaml.value.replace(/\n$/, '')
  const html = hljs.highlight(trimmed, { language: 'yaml' }).value
  return html.split('\n')
})

const errorCount = computed(() => props.compiled.diagnostics.filter((d) => d.level === 'error').length)
const warningCount = computed(() => props.compiled.diagnostics.filter((d) => d.level === 'warning').length)

const sortedDiagnostics = computed(() => {
  return [...props.compiled.diagnostics].sort((a, b) => {
    if (a.level === b.level) return 0
    return a.level === 'error' ? -1 : 1
  })
})

const sdoActiveRange = computed(() => {
  if (hoveredSdoRange.value) return hoveredSdoRange.value
  const cs = activeCompiledSlave.value
  if (!cs || !props.selectedTaskId) return null
  const task = cs.tasks.find((t) => t.taskId === props.selectedTaskId)
  if (!task) return null
  return { start: task.sdoOffset, end: task.sdoOffset + task.sdoBytesLen }
})

const sdoHexRows = computed(() => {
  const cs = activeCompiledSlave.value
  if (!cs) return []
  const rows: { offset: number; bytes: { idx: number; hex: string }[] }[] = []
  for (let offset = 0; offset < cs.argBuf.length; offset += 16) {
    const bytes: { idx: number; hex: string }[] = []
    for (let i = 0; i < 16 && offset + i < cs.argBuf.length; i++) {
      bytes.push({
        idx: offset + i,
        hex: cs.argBuf[offset + i].toString(16).toUpperCase().padStart(2, '0'),
      })
    }
    rows.push({ offset, bytes })
  }
  return rows
})

function isByteHighlighted(byteIdx: number): boolean {
  const r = sdoActiveRange.value
  return r !== null && byteIdx >= r.start && byteIdx < r.end
}

function fmtOffset(n: number): string {
  return n.toString(16).toUpperCase().padStart(4, '0')
}

async function copyText(text: string, label: string) {
  try {
    await navigator.clipboard.writeText(text)
    pushToast(`已复制 ${label}`, 'success')
  } catch {
    pushToast('复制失败，请手动选中', 'error')
  }
}
</script>

<template>
  <aside class="out-root">
    <!-- Pane Header Tabs -->
    <div class="out-header">
      <div class="out-tabs">
        <button
          type="button"
          class="out-tab"
          :class="{ 'is-active': activeTab === 'yaml' }"
          @click="emit('update:activeTab', 'yaml')"
        >
          YAML
        </button>
        <button
          type="button"
          class="out-tab"
          :class="{ 'is-active': activeTab === 'sdo' }"
          @click="emit('update:activeTab', 'sdo')"
        >
          SDO 字节
        </button>
        <button
          type="button"
          class="out-tab"
          :class="{ 'is-active': activeTab === 'diagnostics' }"
          @click="emit('update:activeTab', 'diagnostics')"
        >
          <span>诊断</span>
          <span
            v-if="errorCount > 0"
            class="tab-count is-err mono"
          >
            {{ errorCount }}
          </span>
          <span
            v-else-if="warningCount > 0"
            class="tab-count is-warn mono"
          >
            {{ warningCount }}
          </span>
        </button>
      </div>
    </div>

    <!-- YAML TAB -->
    <div v-if="activeTab === 'yaml'" class="out-pane">
      <div class="out-toolbar">
        <div class="seg-group">
          <button
            type="button"
            class="seg-btn"
            :class="{ 'is-active': exportMode === 'rust-full' }"
            title="包含 interface / cycle_us / module_type"
            @click="emit('update:exportMode', 'rust-full')"
          >
            Rust
          </button>
          <button
            type="button"
            class="seg-btn"
            :class="{ 'is-active': exportMode === 'ecat-v2-pure' }"
            title="仅输出 slaves:，原生兼容 EcatV2_Master"
            @click="emit('update:exportMode', 'ecat-v2-pure')"
          >
            EcatV2
          </button>
        </div>

        <div v-if="selectedSlaveId" class="seg-group">
          <button
            type="button"
            class="seg-btn"
            :class="{ 'is-active': yamlScope === 'full' }"
            @click="yamlScope = 'full'"
          >
            全部
          </button>
          <button
            type="button"
            class="seg-btn mono"
            :class="{ 'is-active': yamlScope === 'slave' }"
            @click="yamlScope = 'slave'"
          >
            当前从站
          </button>
        </div>

        <div class="toolbar-spacer" />

        <button
          type="button"
          class="btn btn-xs"
          title="复制 YAML"
          @click="copyText(displayedYaml, 'YAML')"
        >
          复制
        </button>
        <button
          type="button"
          class="btn btn-xs"
          :disabled="compiled.slaves.length === 0"
          title="下载 config.yaml"
          @click="emit('download')"
        >
          下载
        </button>
      </div>

      <div class="code-scroll">
        <table class="code-table mono">
          <tbody>
            <tr v-for="(line, i) in highlightedLines" :key="i">
              <td class="line-no">{{ i + 1 }}</td>
              <td class="line-code"><span class="hljs" v-html="line || ' '" /></td>
            </tr>
          </tbody>
        </table>
      </div>
    </div>

    <!-- SDO HEX TAB -->
    <div v-else-if="activeTab === 'sdo'" class="out-pane">
      <div v-if="!activeCompiledSlave" class="out-empty">
        添加从站后可实时检查编译的 SDO arg_buf 字节流。
      </div>
      <template v-else>
        <div class="out-toolbar">
          <select
            v-if="compiled.slaves.length > 1"
            v-model="sdoSlaveId"
            class="field-select mono sdo-slave-select"
          >
            <option v-for="s in compiled.slaves" :key="s.slaveId" :value="s.slaveId">
              #{{ s.slaveIndex }} sn{{ s.sn }} ({{ s.sdoLen }}B)
            </option>
          </select>
          <span v-else class="mono sdo-single-label">
            sn{{ activeCompiledSlave.sn }} · {{ activeCompiledSlave.sdoLen }} B
          </span>

          <div class="toolbar-spacer" />

          <button
            type="button"
            class="btn btn-xs"
            @click="copyText(formatHexDump(activeCompiledSlave.argBuf), `sn${activeCompiledSlave.sn} SDO Hex`)"
          >
            复制 Hex
          </button>
        </div>

        <div class="sdo-scroll">
          <!-- Interactive Hex Dump -->
          <div class="sdo-section">
            <div class="sdo-section-head">
              <span class="section-label">arg_buf (Little-Endian)</span>
              <span class="mono sdo-len-tag">{{ activeCompiledSlave.sdoLen }} bytes</span>
            </div>
            <div class="hex-dump mono">
              <div v-for="row in sdoHexRows" :key="row.offset" class="hex-row">
                <span class="hex-addr">{{ fmtOffset(row.offset) }}</span>
                <span class="hex-bytes">
                  <span
                    v-for="(b, idx) in row.bytes"
                    :key="b.idx"
                    class="hex-byte"
                    :class="{
                      'is-hi': isByteHighlighted(b.idx),
                      'is-mid-gap': idx === 8,
                    }"
                  >{{ b.hex }}</span>
                </span>
              </div>
            </div>
          </div>

          <!-- Byte Segment Breakdown -->
          <div class="sdo-section">
            <div class="section-label">分段映射（悬停高亮对应字节）</div>
            <div class="seg-table-wrap">
              <table class="seg-table mono">
                <thead>
                  <tr>
                    <th>Offset</th>
                    <th>段</th>
                    <th class="col-r">Len</th>
                  </tr>
                </thead>
                <tbody>
                  <tr
                    class="seg-row"
                    @mouseenter="hoveredSdoRange = { start: 0, end: 1 }"
                    @mouseleave="hoveredSdoRange = null"
                  >
                    <td class="c-muted">0000</td>
                    <td>task_count = {{ activeCompiledSlave.taskCount }}</td>
                    <td class="col-r c-muted">1B</td>
                  </tr>
                  <tr
                    v-for="t in activeCompiledSlave.tasks"
                    :key="t.taskId"
                    class="seg-row is-clickable"
                    :class="{ 'is-selected': selectedTaskId === t.taskId }"
                    @mouseenter="hoveredSdoRange = { start: t.sdoOffset, end: t.sdoOffset + t.sdoBytesLen }"
                    @mouseleave="hoveredSdoRange = null"
                    @click="emit('jumpTo', activeCompiledSlave.slaveId, t.taskId)"
                  >
                    <td class="c-muted">{{ fmtOffset(t.sdoOffset) }}..{{ fmtOffset(t.sdoOffset + t.sdoBytesLen - 1) }}</td>
                    <td>
                      <span class="seg-dot" :style="{ backgroundColor: TASK_CATALOG[t.typeId].color }" />
                      {{ t.appName }} · {{ TASK_CATALOG[t.typeId].shortLabel }}
                    </td>
                    <td class="col-r c-muted">{{ t.sdoBytesLen }}B</td>
                  </tr>
                </tbody>
              </table>
            </div>
          </div>
        </div>
      </template>
    </div>

    <!-- DIAGNOSTICS TAB -->
    <div v-else class="out-pane">
      <div class="diag-scroll">
        <div v-if="compiled.slaves.length === 0" class="out-empty">
          当前拓扑为空。添加从站后将实时校验 SN、PDO 边界、CAN ID 与硬件外设冲突。
        </div>

        <div v-else-if="sortedDiagnostics.length === 0" class="diag-ok-box">
          <div class="diag-ok-title">
            <span class="ok-dot" />
            <span>校验通过 · 0 错误 · 0 警告</span>
          </div>
          <ul class="diag-checklist">
            <li>从站 SN 32-bit 合法性与唯一性检查</li>
            <li>TxPDO / RxPDO 字节偏移与模块硬件上限检查</li>
            <li>CAN1 / CAN2 控制帧与反馈 ID 冲突检查</li>
            <li>板载 TIM / UART / I2C / RC 串口独占性检查</li>
            <li>模块固件任务支持范围检查</li>
          </ul>
        </div>

        <div v-else class="diag-list">
          <button
            v-for="(d, idx) in sortedDiagnostics"
            :key="idx"
            type="button"
            class="diag-item"
            :class="`is-${d.level}`"
            @click="emit('jumpTo', d.slaveId, d.taskId)"
          >
            <span class="diag-sev mono">{{ d.level === 'error' ? 'ERR' : 'WRN' }}</span>
            <div class="diag-body">
              <div v-if="d.slaveSn" class="diag-loc mono">
                sn{{ d.slaveSn }}<template v-if="d.appName"> / {{ d.appName }}</template>
              </div>
              <div class="diag-msg">{{ d.message }}</div>
            </div>
          </button>
        </div>
      </div>
    </div>
  </aside>
</template>

<style scoped>
.out-root {
  display: flex;
  flex-direction: column;
  height: 100%;
  min-height: 0;
  background: var(--bg-panel);
}

.out-header {
  display: flex;
  align-items: center;
  justify-content: space-between;
  height: 38px;
  padding: 0 10px;
  border-bottom: 1px solid var(--border-subtle);
  flex-shrink: 0;
}

.out-tabs {
  display: flex;
  align-items: center;
  gap: 2px;
  height: 100%;
}

.out-tab {
  position: relative;
  display: inline-flex;
  align-items: center;
  gap: 5px;
  height: 100%;
  padding: 0 10px;
  border: none;
  background: transparent;
  color: var(--ink-muted);
  font-family: var(--font-sans);
  font-size: 12px;
  font-weight: 500;
  cursor: pointer;
}

.out-tab:hover {
  color: var(--ink-primary);
}

.out-tab.is-active {
  color: var(--ink-primary);
  font-weight: 600;
}

.out-tab.is-active::after {
  content: '';
  position: absolute;
  left: 6px;
  right: 6px;
  bottom: 0;
  height: 2px;
  background: var(--accent);
}

.tab-count {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  min-width: 16px;
  height: 16px;
  padding: 0 4px;
  border-radius: 99px;
  font-size: 10.5px;
  font-weight: 600;
}

.tab-count.is-err {
  background: var(--danger);
  color: #ffffff;
}

.tab-count.is-warn {
  background: var(--warn-soft);
  color: var(--warn);
  border: 1px solid var(--warn-border);
}

.out-pane {
  display: flex;
  flex-direction: column;
  flex: 1;
  min-height: 0;
}

.out-toolbar {
  display: flex;
  align-items: center;
  gap: 6px;
  padding: 7px 10px;
  border-bottom: 1px solid var(--border-subtle);
  background: var(--bg-subtle);
  flex-shrink: 0;
  flex-wrap: wrap;
}

.toolbar-spacer {
  flex: 1;
}

.sdo-slave-select {
  height: 26px;
  width: auto;
  min-width: 160px;
  padding: 0 8px;
  font-size: 11.5px;
}

.sdo-single-label {
  font-size: 11.5px;
  color: var(--ink-secondary);
  font-weight: 500;
}

/* YAML code view */
.code-scroll {
  flex: 1;
  overflow: auto;
  background: var(--bg-code);
  padding: 8px 0;
}

.code-table {
  width: 100%;
  border-collapse: collapse;
  font-size: 11.5px;
  line-height: 1.55;
}

.line-no {
  width: 1%;
  min-width: 36px;
  padding: 0 10px 0 8px;
  text-align: right;
  color: var(--ink-faint);
  user-select: none;
  vertical-align: top;
}

.line-code {
  padding: 0 14px 0 4px;
  white-space: pre;
}

/* SDO view */
.sdo-scroll {
  flex: 1;
  overflow-y: auto;
  padding: 12px;
  display: flex;
  flex-direction: column;
  gap: 16px;
}

.sdo-section {
  display: flex;
  flex-direction: column;
  gap: 7px;
}

.sdo-section-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
}

.sdo-len-tag {
  font-size: 11px;
  color: var(--ink-muted);
}

.hex-dump {
  padding: 10px 12px;
  border-radius: var(--radius-sm);
  border: 1px solid var(--border-subtle);
  background: var(--bg-code);
  font-size: 11.5px;
  line-height: 1.7;
  overflow-x: auto;
}

.hex-row {
  display: flex;
  gap: 12px;
  white-space: nowrap;
}

.hex-addr {
  color: var(--ink-faint);
  user-select: none;
}

.hex-bytes {
  display: inline-flex;
  gap: 4px;
}

.hex-byte {
  padding: 0 2px;
  border-radius: 2px;
  color: var(--ink-primary);
  transition: background-color 0.1s ease, color 0.1s ease;
}

.hex-byte.is-mid-gap {
  margin-left: 5px;
}

.hex-byte.is-hi {
  background: var(--accent);
  color: #ffffff;
}

.seg-table-wrap {
  border: 1px solid var(--border-subtle);
  border-radius: var(--radius-sm);
  overflow: hidden;
}

.seg-table {
  width: 100%;
  border-collapse: collapse;
  font-size: 11.5px;
}

.seg-table th {
  text-align: left;
  padding: 6px 8px;
  font-weight: 600;
  font-size: 10.5px;
  color: var(--ink-muted);
  background: var(--bg-subtle);
  border-bottom: 1px solid var(--border-subtle);
}

.seg-table td {
  padding: 6px 8px;
  border-bottom: 1px solid var(--border-subtle);
}

.seg-table tr:last-child td {
  border-bottom: none;
}

.seg-row:hover {
  background: var(--bg-hover);
}

.seg-row.is-clickable {
  cursor: pointer;
}

.seg-row.is-selected {
  background: var(--accent-soft);
}

.seg-dot {
  display: inline-block;
  width: 7px;
  height: 7px;
  border-radius: 1px;
  margin-right: 5px;
  vertical-align: middle;
}

.col-r {
  text-align: right;
}

.c-muted {
  color: var(--ink-muted);
}

/* Diagnostics view */
.diag-scroll {
  flex: 1;
  overflow-y: auto;
  padding: 12px;
}

.out-empty {
  padding: 28px 16px;
  text-align: center;
  color: var(--ink-muted);
  font-size: 12px;
  line-height: 1.6;
}

.diag-ok-box {
  padding: 14px;
  border-radius: var(--radius-sm);
  border: 1px solid var(--ok-border);
  background: var(--ok-soft);
  display: flex;
  flex-direction: column;
  gap: 10px;
}

.diag-ok-title {
  display: flex;
  align-items: center;
  gap: 7px;
  font-size: 12.5px;
  font-weight: 600;
  color: var(--ok);
}

.ok-dot {
  width: 7px;
  height: 7px;
  border-radius: 50%;
  background: var(--ok);
}

.diag-checklist {
  margin: 0;
  padding-left: 18px;
  font-size: 12px;
  color: var(--ink-secondary);
  display: flex;
  flex-direction: column;
  gap: 4px;
}

.diag-list {
  display: flex;
  flex-direction: column;
  gap: 6px;
}

.diag-item {
  display: flex;
  align-items: flex-start;
  gap: 8px;
  width: 100%;
  padding: 9px 10px;
  border-radius: var(--radius-sm);
  border: 1px solid var(--border-subtle);
  background: var(--bg-panel);
  text-align: left;
  cursor: pointer;
  transition: border-color 0.12s ease, background-color 0.12s ease;
}

.diag-item:hover {
  background: var(--bg-hover);
  border-color: var(--border-strong);
}

.diag-item.is-error {
  border-left: 3px solid var(--danger);
}

.diag-item.is-warning {
  border-left: 3px solid var(--warn);
}

.diag-sev {
  font-size: 10px;
  font-weight: 700;
  padding: 2px 4px;
  border-radius: 2px;
  flex-shrink: 0;
  margin-top: 1px;
}

.diag-item.is-error .diag-sev {
  color: var(--danger);
  background: var(--danger-soft);
}

.diag-item.is-warning .diag-sev {
  color: var(--warn);
  background: var(--warn-soft);
}

.diag-body {
  display: flex;
  flex-direction: column;
  gap: 2px;
  min-width: 0;
}

.diag-loc {
  font-size: 11px;
  color: var(--ink-muted);
}

.diag-msg {
  font-size: 12px;
  color: var(--ink-primary);
  line-height: 1.45;
}
</style>
