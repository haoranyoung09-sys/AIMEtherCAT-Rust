<script setup lang="ts">
import { computed, reactive, ref, watch } from 'vue'
import { ElMessage, ElMessageBox } from 'element-plus'
import {
  ArrowDown,
  ArrowUp,
  CopyDocument,
  Delete,
  Download,
  FolderOpened,
  Plus,
  RefreshLeft,
  Upload,
} from '@element-plus/icons-vue'
import ConfigGenerator from './components/ConfigGenerator.vue'
import ImportYamlDialog from './components/ImportYamlDialog.vue'
import PdoBar from './components/PdoBar.vue'
import TaskForm from './components/TaskForm.vue'
import {
  ACTUATOR_TASK_IDS,
  MODULE_LIST,
  MODULE_SPECS,
  SENSOR_TASK_IDS,
  TASK_CATALOG,
  createDefaultTask,
  generateUid,
} from './protocol/catalog'
import { compileTopology, getTaskPdoSizes } from './protocol/compiler'
import type { ImportedTopology } from './protocol/importer'
import { PRESET_TEMPLATES } from './protocol/presets'
import {
  type ExportMode,
  type ModuleTypeCode,
  type SlaveInstance,
  type TaskTypeId,
  type TopologySettings,
} from './protocol/types'

const STORAGE_KEY = 'aim-ecat-task-editor-v1'

const activeTab = ref<'settings' | 'generator'>('settings')
const exportMode = ref<ExportMode>('rust-full')
const importDialogVisible = ref(false)
const expandedSlaveIds = ref<string[]>([])
const expandedTaskIds = ref<string[]>([])

const settings = reactive<TopologySettings>({
  interfaceName: 'enp2s0',
  cycleUs: 1000,
  watchdogTimeoutMs: 20,
  rtCpu: 2,
})

const slaves = ref<SlaveInstance[]>([])

function loadPersistedState() {
  try {
    const raw = localStorage.getItem(STORAGE_KEY)
    if (!raw) return
    const parsed = JSON.parse(raw)
    if (parsed.settings) Object.assign(settings, parsed.settings)
    if (Array.isArray(parsed.slaves)) slaves.value = parsed.slaves
    if (parsed.exportMode === 'rust-full' || parsed.exportMode === 'ecat-v2-pure') {
      exportMode.value = parsed.exportMode
    }
    if (slaves.value.length > 0) {
      expandedSlaveIds.value = [slaves.value[0].id]
    }
  } catch {
    // ignore corrupt storage
  }
}

loadPersistedState()

watch(
  [settings, slaves, exportMode],
  () => {
    try {
      localStorage.setItem(
        STORAGE_KEY,
        JSON.stringify({
          settings,
          slaves: slaves.value,
          exportMode: exportMode.value,
        }),
      )
    } catch {
      // ignore quota errors
    }
  },
  { deep: true },
)

const compiled = computed(() => compileTopology(settings, slaves.value, exportMode.value))

const compiledSlaveMap = computed(() => {
  const m = new Map<string, (typeof compiled.value.slaves)[number]>()
  for (const s of compiled.value.slaves) m.set(s.slaveId, s)
  return m
})

const totalTasks = computed(() => slaves.value.reduce((acc, s) => acc + s.tasks.length, 0))
const errorCount = computed(
  () => compiled.value.diagnostics.filter((d) => d.level === 'error').length,
)
const warningCount = computed(
  () => compiled.value.diagnostics.filter((d) => d.level === 'warning').length,
)

function addModule(moduleType: ModuleTypeCode) {
  const nextSn = String(100001 + slaves.value.length)
  const slave: SlaveInstance = {
    id: generateUid('slave'),
    moduleType,
    sn: nextSn,
    latencyPubTopic: `/ecat/sn${nextSn}/latency`,
    tasks: [],
  }
  slaves.value.push(slave)
  if (!expandedSlaveIds.value.includes(slave.id)) {
    expandedSlaveIds.value.push(slave.id)
  }
}

function cloneSlave(slave: SlaveInstance) {
  const copy: SlaveInstance = JSON.parse(JSON.stringify(slave))
  copy.id = generateUid('slave')
  const numSn = Number(slave.sn)
  copy.sn = Number.isFinite(numSn) ? String(numSn + 1) : `${slave.sn}_2`
  copy.latencyPubTopic = `/ecat/sn${copy.sn}/latency`
  copy.tasks.forEach((t) => {
    t.id = generateUid('task')
  })
  slaves.value.push(copy)
  expandedSlaveIds.value.push(copy.id)
  ElMessage.success(`已克隆从站 sn${copy.sn}`)
}

function removeSlave(slaveId: string) {
  slaves.value = slaves.value.filter((s) => s.id !== slaveId)
  expandedSlaveIds.value = expandedSlaveIds.value.filter((id) => id !== slaveId)
}

function toggleSlaveExpand(slaveId: string) {
  if (expandedSlaveIds.value.includes(slaveId)) {
    expandedSlaveIds.value = expandedSlaveIds.value.filter((id) => id !== slaveId)
  } else {
    expandedSlaveIds.value.push(slaveId)
  }
}

function toggleTaskExpand(taskId: string) {
  if (expandedTaskIds.value.includes(taskId)) {
    expandedTaskIds.value = expandedTaskIds.value.filter((id) => id !== taskId)
  } else {
    expandedTaskIds.value.push(taskId)
  }
}

function isTaskAllowed(moduleType: ModuleTypeCode, taskType: TaskTypeId): boolean {
  const allowed = MODULE_SPECS[moduleType].allowedTaskTypes
  return !allowed || allowed.includes(taskType)
}

function addTask(slave: SlaveInstance, typeId: TaskTypeId) {
  const spec = MODULE_SPECS[slave.moduleType]
  if (spec.allowedTaskTypes && !spec.allowedTaskTypes.includes(typeId)) return
  const task = createDefaultTask(typeId, slave.sn, slave.tasks.length + 1, spec.forcedCanInst)
  slave.tasks.push(task)
  if (!expandedTaskIds.value.includes(task.id)) {
    expandedTaskIds.value.push(task.id)
  }
}

function removeTask(slave: SlaveInstance, taskId: string) {
  slave.tasks = slave.tasks.filter((t) => t.id !== taskId)
  expandedTaskIds.value = expandedTaskIds.value.filter((id) => id !== taskId)
}

function moveTask(slave: SlaveInstance, index: number, delta: -1 | 1) {
  const target = index + delta
  if (target < 0 || target >= slave.tasks.length) return
  const arr = [...slave.tasks]
  const [item] = arr.splice(index, 1)
  arr.splice(target, 0, item)
  slave.tasks = arr
}

function onModuleTypeChange(slave: SlaveInstance, newType: ModuleTypeCode) {
  const spec = MODULE_SPECS[newType]
  if (spec.forcedCanInst) {
    slave.tasks.forEach((t) => {
      if ('canInst' in t) {
        t.canInst = spec.forcedCanInst!
      }
    })
  }
}

function applyPreset(presetId: string) {
  const preset = PRESET_TEMPLATES.find((p) => p.id === presetId)
  if (!preset) return
  const built = preset.build()
  Object.assign(settings, built.settings)
  slaves.value = built.slaves
  expandedSlaveIds.value = built.slaves.map((s) => s.id)
  expandedTaskIds.value = built.slaves[0]?.tasks[0] ? [built.slaves[0].tasks[0].id] : []
  ElMessage.success(`已载入模板：${preset.name}`)
}

function handleImported(payload: ImportedTopology) {
  Object.assign(settings, payload.settings)
  slaves.value = payload.slaves
  expandedSlaveIds.value = payload.slaves.map((s) => s.id)
  expandedTaskIds.value = []
}

function quickDownload() {
  const blob = new Blob([compiled.value.fullYaml], { type: 'text/yaml;charset=utf-8' })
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

async function clearAll() {
  try {
    await ElMessageBox.confirm('确定清空当前所有从站与任务配置吗？', '清空确认', {
      type: 'warning',
      confirmButtonText: '清空',
      cancelButtonText: '取消',
    })
    slaves.value = []
    expandedSlaveIds.value = []
    expandedTaskIds.value = []
    ElMessage.info('已清空全部配置')
  } catch {
    // cancelled
  }
}
</script>

<template>
  <div class="app-shell">
    <!-- Top Header -->
    <header class="app-header">
      <div class="header-inner">
        <div class="brand">
          <div class="brand-badge">ECAT</div>
          <div>
            <h1 class="brand-title">AIMEtherCAT TaskEditor</h1>
            <p class="brand-sub">
              Universal Module 可视化配置器 · 100% 兼容 EcatV2_Master 与 AIMEtherCAT-Rust
            </p>
          </div>
        </div>

        <div class="header-actions">
          <el-dropdown trigger="click" @command="(cmd: string) => applyPreset(cmd)">
            <el-button size="small" :icon="FolderOpened">
              载入预设模板
              <el-icon class="el-icon--right"><ArrowDown /></el-icon>
            </el-button>
            <template #dropdown>
              <el-dropdown-menu>
                <el-dropdown-item
                  v-for="p in PRESET_TEMPLATES"
                  :key="p.id"
                  :command="p.id"
                >
                  <div class="preset-item">
                    <strong>{{ p.name }}</strong>
                    <span>{{ p.desc }}</span>
                  </div>
                </el-dropdown-item>
              </el-dropdown-menu>
            </template>
          </el-dropdown>

          <el-button size="small" :icon="Upload" @click="importDialogVisible = true">
            导入 YAML
          </el-button>

          <el-button
            size="small"
            type="primary"
            :icon="Download"
            :disabled="slaves.length === 0"
            @click="quickDownload"
          >
            导出 config.yaml
          </el-button>

          <el-button
            size="small"
            type="danger"
            plain
            :icon="RefreshLeft"
            :disabled="slaves.length === 0"
            @click="clearAll"
          >
            清空
          </el-button>
        </div>
      </div>
    </header>

    <!-- Main Container -->
    <main class="app-main">
      <!-- Live Status Summary Strip -->
      <div class="status-strip">
        <div class="status-metrics">
          <span class="metric-pill">从站数：<strong>{{ slaves.length }}</strong></span>
          <span class="metric-pill">总任务数：<strong>{{ totalTasks }}</strong></span>
          <span class="metric-pill mono">周期：{{ settings.cycleUs }} µs ({{ (1_000_000 / Math.max(settings.cycleUs, 1)).toFixed(0) }} Hz)</span>
        </div>
        <div class="status-health">
          <el-tag v-if="errorCount > 0" type="danger" effect="dark" size="small">
            {{ errorCount }} 项错误
          </el-tag>
          <el-tag v-if="warningCount > 0" type="warning" effect="plain" size="small">
            {{ warningCount }} 项警告
          </el-tag>
          <el-tag
            v-if="slaves.length > 0 && errorCount === 0 && warningCount === 0"
            type="success"
            effect="plain"
            size="small"
          >
            全部校验通过
          </el-tag>
          <span class="autosave-hint">已开启浏览器自动保存</span>
        </div>
      </div>

      <!-- Main Tabs -->
      <el-tabs v-model="activeTab" class="main-tabs">
        <el-tab-pane label="Module Settings（模块与任务配置）" name="settings">
          <div class="settings-stack">
            <!-- Collapsible Master Settings -->
            <el-collapse class="master-collapse">
              <el-collapse-item title="主站运行参数（AIMEtherCAT-Rust 完整模式可选：interface / cycle_us / watchdog / rt_cpu）">
                <el-form label-position="top" size="small" class="master-grid">
                  <el-form-item label="网卡接口 interface">
                    <el-input v-model="settings.interfaceName" placeholder="enp2s0" class="mono" />
                  </el-form-item>
                  <el-form-item label="EtherCAT 周期 cycle_us (µs)">
                    <el-input-number v-model="settings.cycleUs" :min="250" :max="10000" :step="250" controls-position="right" style="width: 100%" />
                  </el-form-item>
                  <el-form-item label="看门狗超时 watchdog_timeout_ms (ms)">
                    <el-input-number v-model="settings.watchdogTimeoutMs" :min="5" :max="1000" :step="5" controls-position="right" style="width: 100%" />
                  </el-form-item>
                  <el-form-item label="实时线程绑核 rt_cpu（留空不绑定）">
                    <el-input-number
                      v-model="settings.rtCpu"
                      :min="0"
                      :max="64"
                      controls-position="right"
                      placeholder="可选"
                      style="width: 100%"
                    />
                  </el-form-item>
                </el-form>
              </el-collapse-item>
            </el-collapse>

            <!-- Add Module Bar -->
            <el-card shadow="never" class="add-module-card">
              <div class="section-caption">添加通用从站模块 (Add Module)</div>
              <div class="module-btn-row">
                <el-button
                  v-for="mod in MODULE_LIST"
                  :key="mod.code"
                  type="primary"
                  plain
                  :icon="Plus"
                  @click="addModule(mod.code)"
                >
                  {{ mod.name }}
                  <span class="btn-sub mono">({{ mod.txPdoLimit }}/{{ mod.rxPdoLimit }}B)</span>
                </el-button>
              </div>
            </el-card>

            <!-- Empty State -->
            <el-card v-if="slaves.length === 0" shadow="never" class="empty-card">
              <el-empty description="尚未添加从站模块。请点击上方按钮添加模块，或右上角「载入预设模板 / 导入 YAML」快速开始。" />
            </el-card>

            <!-- Module Cards -->
            <el-card
              v-for="(slave, sIdx) in slaves"
              :key="slave.id"
              shadow="never"
              class="slave-card"
            >
              <!-- Slave Header Row -->
              <div class="slave-row">
                <div class="slave-row-left">
                  <el-button
                    size="small"
                    text
                    class="expand-btn"
                    @click="toggleSlaveExpand(slave.id)"
                  >
                    <el-icon>
                      <ArrowDown v-if="expandedSlaveIds.includes(slave.id)" />
                      <ArrowUp v-else />
                    </el-icon>
                  </el-button>

                  <el-tag type="primary" effect="dark" size="small">Slave {{ sIdx + 1 }}</el-tag>

                  <el-select
                    v-model="slave.moduleType"
                    size="small"
                    style="width: 245px"
                    @change="(val: ModuleTypeCode) => onModuleTypeChange(slave, val)"
                  >
                    <el-option
                      v-for="m in MODULE_LIST"
                      :key="m.code"
                      :label="m.name"
                      :value="m.code"
                    />
                  </el-select>

                  <div class="inline-field">
                    <span class="field-lbl">SN</span>
                    <el-input
                      v-model="slave.sn"
                      size="small"
                      placeholder="32-bit 十进制序列号"
                      style="width: 145px"
                      class="mono"
                    />
                  </div>

                  <div class="inline-field topic-field">
                    <span class="field-lbl">Latency Topic</span>
                    <el-input
                      v-model="slave.latencyPubTopic"
                      size="small"
                      :placeholder="`/ecat/sn${slave.sn || '0'}/latency`"
                    />
                  </div>
                </div>

                <div class="slave-row-right">
                  <template v-if="compiledSlaveMap.get(slave.id)">
                    <el-tag
                      :type="compiledSlaveMap.get(slave.id)!.txOverflow ? 'danger' : 'info'"
                      size="small"
                      effect="plain"
                      class="mono"
                    >
                      Tx {{ compiledSlaveMap.get(slave.id)!.txPdoUsed }}/{{ compiledSlaveMap.get(slave.id)!.moduleSpec.txPdoLimit }}B
                    </el-tag>
                    <el-tag
                      :type="compiledSlaveMap.get(slave.id)!.rxOverflow ? 'danger' : 'info'"
                      size="small"
                      effect="plain"
                      class="mono"
                    >
                      Rx {{ compiledSlaveMap.get(slave.id)!.rxPdoUsed }}/{{ compiledSlaveMap.get(slave.id)!.moduleSpec.rxPdoLimit }}B
                    </el-tag>
                    <el-tag type="info" size="small" effect="plain" class="mono">
                      SDO {{ compiledSlaveMap.get(slave.id)!.sdoLen }}B
                    </el-tag>
                  </template>

                  <el-tooltip content="克隆该从站" placement="top">
                    <el-button size="small" :icon="CopyDocument" circle @click="cloneSlave(slave)" />
                  </el-tooltip>
                  <el-tooltip content="删除该从站" placement="top">
                    <el-button
                      size="small"
                      type="danger"
                      plain
                      :icon="Delete"
                      circle
                      @click="removeSlave(slave.id)"
                    />
                  </el-tooltip>
                </div>
              </div>

              <!-- Expanded Slave Body -->
              <div v-if="expandedSlaveIds.includes(slave.id)" class="slave-body">
                <!-- Firmware Restriction Notice -->
                <el-alert
                  v-if="MODULE_SPECS[slave.moduleType].firmwareNote"
                  :title="MODULE_SPECS[slave.moduleType].firmwareNote"
                  type="info"
                  show-icon
                  :closable="false"
                />

                <!-- Live PDO Bars -->
                <div v-if="compiledSlaveMap.get(slave.id)" class="inline-pdo-grid">
                  <PdoBar
                    label="TxPDO"
                    direction-hint="Slave → Master"
                    :used="compiledSlaveMap.get(slave.id)!.txPdoUsed"
                    :limit="compiledSlaveMap.get(slave.id)!.moduleSpec.txPdoLimit"
                    :slices="compiledSlaveMap.get(slave.id)!.txSlices"
                  />
                  <PdoBar
                    label="RxPDO"
                    direction-hint="Master → Slave"
                    :used="compiledSlaveMap.get(slave.id)!.rxPdoUsed"
                    :limit="compiledSlaveMap.get(slave.id)!.moduleSpec.rxPdoLimit"
                    :slices="compiledSlaveMap.get(slave.id)!.rxSlices"
                  />
                </div>

                <!-- Add Task Buttons -->
                <div class="add-task-panel">
                  <div class="task-group">
                    <el-tag type="success" effect="dark" size="small" class="group-badge">
                      RCs / Sensors
                    </el-tag>
                    <div class="task-btn-wrap">
                      <el-button
                        v-for="tid in SENSOR_TASK_IDS"
                        :key="tid"
                        size="small"
                        type="success"
                        plain
                        :disabled="!isTaskAllowed(slave.moduleType, tid)"
                        @click="addTask(slave, tid)"
                      >
                        + {{ TASK_CATALOG[tid].name }}
                      </el-button>
                    </div>
                  </div>

                  <div class="task-group">
                    <el-tag type="warning" effect="dark" size="small" class="group-badge">
                      Actuators
                    </el-tag>
                    <div class="task-btn-wrap">
                      <el-button
                        v-for="tid in ACTUATOR_TASK_IDS"
                        :key="tid"
                        size="small"
                        type="warning"
                        plain
                        :disabled="!isTaskAllowed(slave.moduleType, tid)"
                        @click="addTask(slave, tid)"
                      >
                        + {{ TASK_CATALOG[tid].name }}
                      </el-button>
                    </div>
                  </div>
                </div>

                <!-- Task List -->
                <div class="task-list">
                  <div v-if="slave.tasks.length === 0" class="task-empty">
                    该从站暂无任务，请点击上方按钮添加传感器或执行器任务。
                  </div>

                  <div
                    v-for="(task, tIdx) in slave.tasks"
                    :key="task.id"
                    class="task-item"
                  >
                    <div class="task-header" @click="toggleTaskExpand(task.id)">
                      <div class="task-header-left">
                        <el-icon class="task-caret">
                          <ArrowDown v-if="expandedTaskIds.includes(task.id)" />
                          <ArrowUp v-else />
                        </el-icon>
                        <span
                          class="task-color-bar"
                          :style="{ backgroundColor: TASK_CATALOG[task.typeId].color }"
                        />
                        <span class="mono task-app-tag">app_{{ tIdx + 1 }}</span>
                        <strong class="task-name">{{ TASK_CATALOG[task.typeId].name }}</strong>
                        <el-tag size="small" effect="plain" class="mono">
                          0x{{ task.typeId.toString(16).toUpperCase().padStart(2, '0') }}
                        </el-tag>
                      </div>

                      <div class="task-header-right" @click.stop>
                        <el-tag
                          v-if="getTaskPdoSizes(task).readLen > 0"
                          size="small"
                          type="success"
                          effect="plain"
                          class="mono"
                        >
                          Tx {{ getTaskPdoSizes(task).readLen }}B
                        </el-tag>
                        <el-tag
                          v-if="getTaskPdoSizes(task).writeLen > 0"
                          size="small"
                          type="warning"
                          effect="plain"
                          class="mono"
                        >
                          Rx {{ getTaskPdoSizes(task).writeLen }}B
                        </el-tag>
                        <el-button
                          size="small"
                          text
                          :icon="ArrowUp"
                          :disabled="tIdx === 0"
                          @click="moveTask(slave, tIdx, -1)"
                        />
                        <el-button
                          size="small"
                          text
                          :icon="ArrowDown"
                          :disabled="tIdx === slave.tasks.length - 1"
                          @click="moveTask(slave, tIdx, 1)"
                        />
                        <el-button
                          size="small"
                          type="danger"
                          text
                          :icon="Delete"
                          @click="removeTask(slave, task.id)"
                        />
                      </div>
                    </div>

                    <div v-if="expandedTaskIds.includes(task.id)" class="task-content">
                      <TaskForm
                        :task="task"
                        :slave-sn="slave.sn"
                        :app-index="tIdx + 1"
                        :module-type="slave.moduleType"
                      />
                    </div>
                  </div>
                </div>
              </div>
            </el-card>
          </div>
        </el-tab-pane>

        <el-tab-pane label="Config Generator（YAML 与 SDO 字节预览）" name="generator">
          <ConfigGenerator
            :compiled="compiled"
            :export-mode="exportMode"
            @update:export-mode="(m) => (exportMode = m)"
          />
        </el-tab-pane>
      </el-tabs>
    </main>

    <!-- Footer -->
    <footer class="app-footer">
      <span>AIMEtherCAT-Rust TaskEditor · 纯前端静态部署 · 严格对齐官方 EcatV2 14 任务协议</span>
    </footer>

    <!-- Import YAML Modal -->
    <ImportYamlDialog v-model="importDialogVisible" @imported="handleImported" />
  </div>
</template>

<style scoped>
.app-shell {
  min-height: 100vh;
  display: flex;
  flex-direction: column;
}

.app-header {
  background: #ffffff;
  border-bottom: 1px solid var(--border-color);
  position: sticky;
  top: 0;
  z-index: 20;
}

.header-inner {
  max-width: 1240px;
  margin: 0 auto;
  padding: 12px 20px;
  display: flex;
  justify-content: space-between;
  align-items: center;
  flex-wrap: wrap;
  gap: 12px;
}

.brand {
  display: flex;
  align-items: center;
  gap: 12px;
}

.brand-badge {
  width: 40px;
  height: 40px;
  border-radius: 10px;
  background: linear-gradient(135deg, #2563eb, #0ea5e9);
  color: #ffffff;
  font-weight: 800;
  font-size: 12px;
  letter-spacing: 0.06em;
  display: flex;
  align-items: center;
  justify-content: center;
  box-shadow: 0 2px 8px rgba(37, 99, 235, 0.25);
}

.brand-title {
  margin: 0;
  font-size: 18px;
  font-weight: 700;
  color: var(--text-primary);
}

.brand-sub {
  margin: 2px 0 0;
  font-size: 12.5px;
  color: var(--text-muted);
}

.header-actions {
  display: flex;
  align-items: center;
  flex-wrap: wrap;
  gap: 8px;
}

.preset-item {
  display: flex;
  flex-direction: column;
  gap: 2px;
  padding: 2px 0;
  max-width: 360px;
}

.preset-item span {
  font-size: 11.5px;
  color: var(--text-muted);
  white-space: normal;
  line-height: 1.35;
}

.app-main {
  flex: 1;
  width: 100%;
  max-width: 1240px;
  margin: 0 auto;
  padding: 16px 20px 32px;
}

.status-strip {
  display: flex;
  justify-content: space-between;
  align-items: center;
  flex-wrap: wrap;
  gap: 10px;
  padding: 10px 14px;
  background: #ffffff;
  border: 1px solid var(--border-color);
  border-radius: 8px;
  margin-bottom: 12px;
  font-size: 13px;
}

.status-metrics,
.status-health {
  display: flex;
  align-items: center;
  flex-wrap: wrap;
  gap: 10px;
}

.metric-pill {
  color: var(--text-secondary);
}

.autosave-hint {
  font-size: 12px;
  color: var(--text-muted);
}

.settings-stack {
  display: flex;
  flex-direction: column;
  gap: 14px;
}

.master-collapse {
  background: #ffffff;
  border-radius: 8px;
  overflow: hidden;
  border: 1px solid var(--border-color);
}

.master-collapse :deep(.el-collapse-item__header) {
  padding: 0 16px;
  font-size: 13px;
  font-weight: 600;
  color: var(--text-secondary);
}

.master-collapse :deep(.el-collapse-item__content) {
  padding: 8px 16px 4px;
}

.master-grid {
  display: grid;
  grid-template-columns: repeat(auto-fill, minmax(220px, 1fr));
  gap: 4px 16px;
}

.module-btn-row {
  display: flex;
  flex-wrap: wrap;
  gap: 10px;
}

.btn-sub {
  margin-left: 4px;
  font-size: 11.5px;
  opacity: 0.8;
}

.slave-card {
  border-radius: 10px;
}

.slave-row {
  display: flex;
  justify-content: space-between;
  align-items: center;
  flex-wrap: wrap;
  gap: 10px;
}

.slave-row-left {
  display: flex;
  align-items: center;
  flex-wrap: wrap;
  gap: 10px;
  flex: 1;
}

.slave-row-right {
  display: flex;
  align-items: center;
  flex-wrap: wrap;
  gap: 6px;
}

.expand-btn {
  padding: 4px;
}

.inline-field {
  display: inline-flex;
  align-items: center;
  gap: 6px;
}

.topic-field {
  min-width: 240px;
  flex: 1;
  max-width: 340px;
}

.field-lbl {
  font-size: 12px;
  font-weight: 600;
  color: var(--text-muted);
  white-space: nowrap;
}

.slave-body {
  margin-top: 14px;
  padding-top: 14px;
  border-top: 1px solid var(--border-color);
  display: flex;
  flex-direction: column;
  gap: 14px;
}

.inline-pdo-grid {
  display: grid;
  grid-template-columns: repeat(auto-fit, minmax(320px, 1fr));
  gap: 12px 18px;
  padding: 10px 14px;
  background: var(--bg-subtle);
  border: 1px solid var(--border-color);
  border-radius: 8px;
}

.add-task-panel {
  display: flex;
  flex-direction: column;
  gap: 10px;
  padding: 12px 14px;
  background: #ffffff;
  border: 1px solid var(--border-color);
  border-radius: 8px;
}

.task-group {
  display: flex;
  align-items: flex-start;
  flex-wrap: wrap;
  gap: 8px 12px;
}

.group-badge {
  min-width: 96px;
  justify-content: center;
  margin-top: 2px;
}

.task-btn-wrap {
  display: flex;
  flex-wrap: wrap;
  gap: 6px;
  flex: 1;
}

.task-list {
  display: flex;
  flex-direction: column;
  gap: 8px;
}

.task-empty {
  padding: 18px;
  text-align: center;
  color: var(--text-muted);
  font-size: 13px;
  background: var(--bg-subtle);
  border: 1px dashed #cbd5e1;
  border-radius: 8px;
}

.task-item {
  border: 1px solid var(--border-color);
  border-radius: 8px;
  overflow: hidden;
  background: #ffffff;
}

.task-header {
  display: flex;
  justify-content: space-between;
  align-items: center;
  flex-wrap: wrap;
  gap: 8px;
  padding: 9px 12px;
  cursor: pointer;
  user-select: none;
  transition: background 0.15s ease;
}

.task-header:hover {
  background: #f8fafc;
}

.task-header-left,
.task-header-right {
  display: flex;
  align-items: center;
  gap: 8px;
}

.task-caret {
  color: var(--text-muted);
}

.task-color-bar {
  width: 4px;
  height: 18px;
  border-radius: 2px;
}

.task-app-tag {
  font-size: 12px;
  font-weight: 700;
  color: var(--text-secondary);
}

.task-name {
  font-size: 13.5px;
  color: var(--text-primary);
}

.task-content {
  padding: 0 12px 12px;
}

.app-footer {
  text-align: center;
  padding: 16px;
  font-size: 12px;
  color: var(--text-muted);
  border-top: 1px solid var(--border-color);
  background: #ffffff;
}
</style>
