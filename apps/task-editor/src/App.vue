<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, onMounted, reactive, ref, watch } from 'vue'
import ConfigGenerator from './components/ConfigGenerator.vue'
import ImportYamlDialog from './components/ImportYamlDialog.vue'
import PdoBar from './components/PdoBar.vue'
import TaskForm from './components/TaskForm.vue'
import ToastHost from './components/ToastHost.vue'
import { pushToast } from './composables/useToast'
import {
  ACTUATOR_TASK_IDS,
  MODULE_LIST,
  MODULE_SPECS,
  SENSOR_TASK_IDS,
  TASK_CATALOG,
  createDefaultTask,
  describeTaskSummary,
  generateUid,
} from './protocol/catalog'
import { compileTopology, getTaskPdoSizes } from './protocol/compiler'
import { importConfigYaml, type ImportedTopology } from './protocol/importer'
import { PRESET_TEMPLATES } from './protocol/presets'
import {
  type ExportMode,
  type ModuleTypeCode,
  type SlaveInstance,
  type TaskTypeId,
  type TopologySettings,
} from './protocol/types'

const STORAGE_KEY = 'aim-ecat-task-editor-v1'
const THEME_KEY = 'aim-ecat-task-editor-theme'

type MainTab = 'settings' | 'generator'

const theme = ref<'light' | 'dark'>('light')
const activeTab = ref<MainTab>('settings')
const exportMode = ref<ExportMode>('rust-full')

const importDialogOpen = ref(false)
const confirmClearOpen = ref(false)
const confirmExportErrOpen = ref(false)
const presetMenuOpen = ref(false)
const dragOverlayVisible = ref(false)

const settings = reactive<TopologySettings>({
  interfaceName: 'enp2s0',
  cycleUs: 1000,
  watchdogTimeoutMs: 20,
  rtCpu: 2,
})

const slaves = ref<SlaveInstance[]>([])

// Expansion states for nested tables (allows opening multiple modules/tasks at once)
const expandedSlaves = reactive<Record<string, boolean>>({})
const expandedTasks = reactive<Record<string, boolean>>({})

function initTheme() {
  try {
    const saved = localStorage.getItem(THEME_KEY)
    if (saved === 'dark' || saved === 'light') {
      theme.value = saved
    }
  } catch {
    // ignore
  }
  document.documentElement.setAttribute('data-theme', theme.value)
}

function toggleTheme() {
  theme.value = theme.value === 'light' ? 'dark' : 'light'
  document.documentElement.setAttribute('data-theme', theme.value)
  try {
    localStorage.setItem(THEME_KEY, theme.value)
  } catch {
    // ignore
  }
}

initTheme()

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
      expandedSlaves[slaves.value[0].id] = true
    }
  } catch {
    // ignore corrupt storage
  }
}

loadPersistedState()

let saveTimer: ReturnType<typeof setTimeout> | null = null

function persistStateNow() {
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
}

watch(
  [settings, slaves, exportMode],
  () => {
    if (saveTimer !== null) clearTimeout(saveTimer)
    saveTimer = setTimeout(() => {
      saveTimer = null
      persistStateNow()
    }, 250)
  },
  { deep: true },
)

const compiled = computed(() => compileTopology(settings, slaves.value, exportMode.value))

const compiledSlaveMap = computed(() => {
  const m = new Map<string, (typeof compiled.value.slaves)[number]>()
  for (const s of compiled.value.slaves) m.set(s.slaveId, s)
  return m
})

const duplicateSnSet = computed(() => {
  const counts = new Map<string, number>()
  for (const s of slaves.value) {
    const key = s.sn.trim()
    if (!key) continue
    counts.set(key, (counts.get(key) ?? 0) + 1)
  }
  const dups = new Set<string>()
  for (const [k, v] of counts.entries()) {
    if (v > 1) dups.add(k)
  }
  return dups
})

const totalTasks = computed(() => slaves.value.reduce((acc, s) => acc + s.tasks.length, 0))
const errorCount = computed(
  () => compiled.value.diagnostics.filter((d) => d.level === 'error').length,
)
const warningCount = computed(
  () => compiled.value.diagnostics.filter((d) => d.level === 'warning').length,
)

const presetSummaries = computed(() =>
  PRESET_TEMPLATES.map((p) => {
    const built = p.build()
    const taskCount = built.slaves.reduce((acc, s) => acc + s.tasks.length, 0)
    return {
      id: p.id,
      name: p.name,
      desc: p.desc,
      slaveCount: built.slaves.length,
      taskCount,
    }
  }),
)

function isSnInvalid(slave: SlaveInstance): boolean {
  const s = slave.sn.trim()
  if (!/^\d+$/.test(s)) return true
  const n = Number(s)
  if (!Number.isSafeInteger(n) || n < 0 || n > 0xffffffff) return true
  return duplicateSnSet.value.has(s)
}

function isTaskAllowed(moduleType: ModuleTypeCode, tid: TaskTypeId): boolean {
  const spec = MODULE_SPECS[moduleType]
  return !spec.allowedTaskTypes || spec.allowedTaskTypes.includes(tid)
}

function taskButtonTooltip(tid: TaskTypeId): string {
  const meta = TASK_CATALOG[tid]
  const sample = createDefaultTask(tid, '0', 1)
  const { readLen, writeLen } = getTaskPdoSizes(sample)
  const parts: string[] = [meta.busLabel]
  if (readLen > 0) parts.push(`Tx ${readLen}B`)
  if (writeLen > 0) parts.push(`Rx ${writeLen}B`)
  return `${meta.name} (${parts.join(' · ')})`
}

function addModule(moduleType: ModuleTypeCode) {
  let candidate = 100001 + slaves.value.length
  const used = new Set(slaves.value.map((s) => s.sn.trim()))
  while (used.has(String(candidate))) candidate++
  const nextSn = String(candidate)

  const slave: SlaveInstance = {
    id: generateUid('slave'),
    moduleType,
    sn: nextSn,
    latencyPubTopic: '',
    tasks: [],
  }
  slaves.value.push(slave)
  expandedSlaves[slave.id] = true
  activeTab.value = 'settings'
}

function cloneSlave(slave: SlaveInstance) {
  const copy: SlaveInstance = JSON.parse(JSON.stringify(slave))
  copy.id = generateUid('slave')
  const used = new Set(slaves.value.map((s) => s.sn.trim()))
  const numSn = Number(slave.sn)
  if (Number.isInteger(numSn) && numSn >= 0 && slave.sn.trim() !== '') {
    let candidate = numSn + 1
    while (used.has(String(candidate))) candidate++
    copy.sn = String(candidate)
  } else {
    let suffix = 2
    while (used.has(`${slave.sn}_${suffix}`)) suffix++
    copy.sn = `${slave.sn}_${suffix}`
  }
  if (copy.latencyPubTopic) {
    copy.latencyPubTopic = `/ecat/sn${copy.sn}/latency`
  }
  copy.tasks.forEach((t) => {
    t.id = generateUid('task')
  })
  slaves.value.push(copy)
  expandedSlaves[copy.id] = true
  pushToast(`已复制从站 sn${copy.sn}`, 'success')
}

function removeSlave(slaveId: string) {
  slaves.value = slaves.value.filter((s) => s.id !== slaveId)
  delete expandedSlaves[slaveId]
}

function moveSlave(index: number, delta: -1 | 1) {
  const target = index + delta
  if (target < 0 || target >= slaves.value.length) return
  const arr = [...slaves.value]
  const [item] = arr.splice(index, 1)
  arr.splice(target, 0, item)
  slaves.value = arr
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

function upgradeToLargePdo(slave: SlaveInstance) {
  slave.moduleType = 0x04
  pushToast(`sn${slave.sn || '0'} 已切换为 H750 Large PDO V. (112B)`, 'success')
}

function addTaskToSlave(slave: SlaveInstance, typeId: TaskTypeId) {
  if (!isTaskAllowed(slave.moduleType, typeId)) return
  const spec = MODULE_SPECS[slave.moduleType]
  const task = createDefaultTask(typeId, slave.sn, slave.tasks.length + 1, spec.forcedCanInst)
  // Keep topics empty by default so dynamic placeholder reflects live SN / app index, matching reference behavior
  task.pubTopic = ''
  task.subTopic = ''
  slave.tasks.push(task)
  expandedTasks[task.id] = true
}

function removeTask(slave: SlaveInstance, taskId: string) {
  slave.tasks = slave.tasks.filter((t) => t.id !== taskId)
  delete expandedTasks[taskId]
}

function moveTask(slave: SlaveInstance, index: number, delta: -1 | 1) {
  const target = index + delta
  if (target < 0 || target >= slave.tasks.length) return
  const arr = [...slave.tasks]
  const [item] = arr.splice(index, 1)
  arr.splice(target, 0, item)
  slave.tasks = arr
}

function toggleAllTasksForSlave(slave: SlaveInstance) {
  const anyExpanded = slave.tasks.some((t) => expandedTasks[t.id])
  for (const t of slave.tasks) {
    expandedTasks[t.id] = !anyExpanded
  }
}

function focusTaskInSlave(slaveId: string, taskId: string) {
  expandedSlaves[slaveId] = true
  expandedTasks[taskId] = true
  nextTick(() => {
    const el = document.getElementById(`task-row-${taskId}`)
    el?.scrollIntoView({ behavior: 'smooth', block: 'center' })
  })
}

function jumpToNode(slaveId: string | undefined, taskId?: string) {
  activeTab.value = 'settings'
  if (!slaveId) return
  expandedSlaves[slaveId] = true
  if (taskId) {
    expandedTasks[taskId] = true
  }
  nextTick(() => {
    const el = taskId
      ? document.getElementById(`task-row-${taskId}`)
      : document.getElementById(`slave-row-${slaveId}`)
    el?.scrollIntoView({ behavior: 'smooth', block: 'center' })
  })
}

function applyPreset(presetId: string) {
  const preset = PRESET_TEMPLATES.find((p) => p.id === presetId)
  if (!preset) return
  const built = preset.build()
  Object.assign(settings, built.settings)
  slaves.value = built.slaves
  for (const k of Object.keys(expandedSlaves)) delete expandedSlaves[k]
  for (const k of Object.keys(expandedTasks)) delete expandedTasks[k]
  if (built.slaves[0]) {
    expandedSlaves[built.slaves[0].id] = true
  }
  presetMenuOpen.value = false
  activeTab.value = 'settings'
  pushToast(`已载入预设：${preset.name}`, 'success')
}

function handleImported(payload: ImportedTopology) {
  Object.assign(settings, payload.settings)
  slaves.value = payload.slaves
  for (const k of Object.keys(expandedSlaves)) delete expandedSlaves[k]
  for (const k of Object.keys(expandedTasks)) delete expandedTasks[k]
  if (payload.slaves[0]) {
    expandedSlaves[payload.slaves[0].id] = true
  }
  activeTab.value = 'settings'
}

function doDownloadFile() {
  if (slaves.value.length === 0) return
  const blob = new Blob([compiled.value.fullYaml], { type: 'text/yaml;charset=utf-8' })
  const url = URL.createObjectURL(blob)
  const a = document.createElement('a')
  a.href = url
  a.download = 'config.yaml'
  document.body.appendChild(a)
  a.click()
  document.body.removeChild(a)
  URL.revokeObjectURL(url)
  pushToast('已导出 config.yaml', 'success')
}

function requestDownload() {
  if (slaves.value.length === 0) return
  if (errorCount.value > 0) {
    confirmExportErrOpen.value = true
    return
  }
  doDownloadFile()
}

function confirmClearAll() {
  slaves.value = []
  for (const k of Object.keys(expandedSlaves)) delete expandedSlaves[k]
  for (const k of Object.keys(expandedTasks)) delete expandedTasks[k]
  confirmClearOpen.value = false
  pushToast('已清空全部模块', 'info')
}

// Drag & Drop YAML anywhere on window
let dragDepth = 0
function onWindowDragEnter(e: DragEvent) {
  if (e.dataTransfer?.types?.includes('Files')) {
    dragDepth++
    dragOverlayVisible.value = true
  }
}
function onWindowDragLeave() {
  dragDepth = Math.max(0, dragDepth - 1)
  if (dragDepth === 0) dragOverlayVisible.value = false
}
function onWindowDragOver(e: DragEvent) {
  if (e.dataTransfer?.types?.includes('Files')) {
    e.preventDefault()
  }
}
function onWindowDrop(e: DragEvent) {
  e.preventDefault()
  dragDepth = 0
  dragOverlayVisible.value = false
  const file = e.dataTransfer?.files?.[0]
  if (!file) return
  const reader = new FileReader()
  reader.onload = () => {
    try {
      const res = importConfigYaml(String(reader.result ?? ''))
      handleImported(res)
      pushToast(`已导入 ${res.slaves.length} 个从站`, 'success')
    } catch (err) {
      pushToast(err instanceof Error ? err.message : String(err), 'error', 4000)
    }
  }
  reader.readAsText(file, 'utf-8')
}

function onGlobalClick(e: MouseEvent) {
  const target = e.target as HTMLElement | null
  if (!target?.closest('.popover-anchor')) {
    presetMenuOpen.value = false
  }
}

function onGlobalKeydown(e: KeyboardEvent) {
  if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === 's') {
    e.preventDefault()
    requestDownload()
  } else if (e.key === 'Escape') {
    presetMenuOpen.value = false
    confirmClearOpen.value = false
    confirmExportErrOpen.value = false
  }
}

onMounted(() => {
  window.addEventListener('click', onGlobalClick)
  window.addEventListener('keydown', onGlobalKeydown)
  window.addEventListener('dragenter', onWindowDragEnter)
  window.addEventListener('dragleave', onWindowDragLeave)
  window.addEventListener('dragover', onWindowDragOver)
  window.addEventListener('drop', onWindowDrop)
})

onBeforeUnmount(() => {
  if (saveTimer !== null) {
    clearTimeout(saveTimer)
    saveTimer = null
    persistStateNow()
  }
  window.removeEventListener('click', onGlobalClick)
  window.removeEventListener('keydown', onGlobalKeydown)
  window.removeEventListener('dragenter', onWindowDragEnter)
  window.removeEventListener('dragleave', onWindowDragLeave)
  window.removeEventListener('dragover', onWindowDragOver)
  window.removeEventListener('drop', onWindowDrop)
})
</script>

<template>
  <div class="page-shell">
    <div class="page-container">
      <!-- Clean Header -->
      <header class="page-header">
        <div class="title-block">
          <svg width="22" height="22" viewBox="0 0 24 24" fill="none" aria-hidden="true">
            <rect x="2" y="2" width="20" height="20" rx="5" fill="var(--accent)" />
            <path d="M7 8h4M7 12h10M7 16h6" stroke="#ffffff" stroke-width="2" stroke-linecap="round" />
            <circle cx="16.5" cy="8" r="2" fill="#fde047" />
          </svg>
          <h1 class="page-title">AIMEtherCAT EtherCAT Module Configuration</h1>
        </div>

        <div class="header-actions">
          <!-- Presets Popover -->
          <div class="popover-anchor">
            <button
              type="button"
              class="btn btn-sm"
              @click.stop="presetMenuOpen = !presetMenuOpen"
            >
              预设模板 ▾
            </button>
            <div v-if="presetMenuOpen" class="popover-menu">
              <div class="popover-head">一键载入硬件预设</div>
              <button
                v-for="p in presetSummaries"
                :key="p.id"
                type="button"
                class="preset-item"
                @click="applyPreset(p.id)"
              >
                <div class="preset-top">
                  <span class="preset-name">{{ p.name }}</span>
                  <span class="mono preset-stat">{{ p.slaveCount }}S · {{ p.taskCount }}T</span>
                </div>
                <div class="preset-desc">{{ p.desc }}</div>
              </button>
            </div>
          </div>

          <button type="button" class="btn btn-sm" @click="importDialogOpen = true">
            导入 YAML
          </button>

          <button
            type="button"
            class="btn btn-primary btn-sm"
            :disabled="slaves.length === 0"
            title="导出 config.yaml (Ctrl+S)"
            @click="requestDownload"
          >
            导出 YAML
          </button>

          <button
            type="button"
            class="btn btn-ghost btn-icon"
            :title="theme === 'light' ? '切换深色模式' : '切换浅色模式'"
            @click="toggleTheme"
          >
            <svg v-if="theme === 'light'" width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8">
              <path d="M21 12.79A9 9 0 1 1 11.21 3 7 7 0 0 0 21 12.79z" />
            </svg>
            <svg v-else width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8">
              <circle cx="12" cy="12" r="4" />
              <path d="M12 2v2M12 20v2M4.93 4.93l1.41 1.41M17.66 17.66l1.41 1.41M2 12h2M20 12h2M4.93 19.07l1.41-1.41M17.66 6.34l1.41-1.41" />
            </svg>
          </button>
        </div>
      </header>

      <!-- Top-Level 2-Tab Bar (modeled after reference) -->
      <nav class="main-tabs" role="tablist">
        <button
          type="button"
          role="tab"
          class="main-tab"
          :class="{ 'is-active': activeTab === 'settings' }"
          @click="activeTab = 'settings'"
        >
          <span>模块配置 (Module Settings)</span>
          <span v-if="slaves.length > 0" class="tab-pill mono">{{ slaves.length }}</span>
        </button>

        <button
          type="button"
          role="tab"
          class="main-tab"
          :class="{ 'is-active': activeTab === 'generator' }"
          @click="activeTab = 'generator'"
        >
          <span>配置生成 (Config Generator)</span>
          <span v-if="slaves.length > 0 && errorCount > 0" class="chip chip-danger mono">
            {{ errorCount }} 错误
          </span>
          <span v-else-if="slaves.length > 0 && warningCount > 0" class="chip chip-warn mono">
            {{ warningCount }} 警告
          </span>
          <span v-else-if="slaves.length > 0" class="chip chip-ok">OK</span>
        </button>
      </nav>

      <!-- TAB 1: MODULE SETTINGS -->
      <main v-if="activeTab === 'settings'" class="tab-body">
        <!-- Add Module Section -->
        <div class="el-divider">
          <span class="el-divider-label">添加模块 (Add Module)</span>
        </div>

        <div class="add-module-bar">
          <button
            v-for="mod in MODULE_LIST"
            :key="mod.code"
            type="button"
            class="btn add-mod-btn"
            @click="addModule(mod.code)"
          >
            <span>{{ mod.name }}</span>
            <span class="mod-cap mono">
              {{ mod.txPdoLimit }}/{{ mod.rxPdoLimit }}B
            </span>
          </button>
        </div>

        <!-- Module List Section -->
        <div class="el-divider">
          <span class="el-divider-label">
            模块列表 (Module List · {{ slaves.length }} 从站 / {{ totalTasks }} 任务)
          </span>
        </div>

        <!-- Empty State -->
        <div v-if="slaves.length === 0" class="empty-module-box">
          <p class="empty-msg">
            点击上方按钮添加 EtherCAT 从站模块，或直接拖入 <code class="mono">config.yaml</code> 文件导入。
          </p>
          <div class="quick-presets">
            <span class="qp-lbl">快速模板：</span>
            <button
              v-for="p in presetSummaries"
              :key="p.id"
              type="button"
              class="btn btn-xs"
              @click="applyPreset(p.id)"
            >
              {{ p.name.split(' (')[0] }}
            </button>
          </div>
        </div>

        <!-- Expandable Module List Table -->
        <div v-else class="mod-table-wrap">
          <div class="mod-table-head">
            <span class="col-exp" />
            <span class="col-type">模块类型</span>
            <span class="col-sn">序列号 (SN)</span>
            <span class="col-topic">延迟话题 (Latency)</span>
            <span class="col-pdo">PDO 状态</span>
            <span class="col-ops">
              操作
              <button
                type="button"
                class="btn btn-danger-ghost btn-xs clear-all-btn"
                title="清空全部模块"
                @click="confirmClearOpen = true"
              >
                清空
              </button>
            </span>
          </div>

          <div
            v-for="(slave, sIdx) in slaves"
            :key="slave.id"
            :id="`slave-row-${slave.id}`"
            class="mod-row-group"
          >
            <!-- Module Summary Row -->
            <div
              class="mod-row"
              :class="{ 'is-expanded': expandedSlaves[slave.id] }"
            >
              <button
                type="button"
                class="exp-btn"
                :aria-expanded="Boolean(expandedSlaves[slave.id])"
                title="展开/收起模块任务"
                @click="expandedSlaves[slave.id] = !expandedSlaves[slave.id]"
              >
                <svg
                  class="exp-chevron"
                  :class="{ 'is-open': expandedSlaves[slave.id] }"
                  width="14"
                  height="14"
                  viewBox="0 0 24 24"
                  fill="none"
                  stroke="currentColor"
                  stroke-width="2.2"
                >
                  <polyline points="9 6 15 12 9 18" />
                </svg>
              </button>

              <div class="col-type">
                <select
                  v-model.number="slave.moduleType"
                  class="field-select mod-type-select"
                  @change="onModuleTypeChange(slave, slave.moduleType)"
                >
                  <option v-for="m in MODULE_LIST" :key="m.code" :value="m.code">
                    {{ m.name }}
                  </option>
                </select>
              </div>

              <div class="col-sn">
                <input
                  v-model="slave.sn"
                  type="text"
                  placeholder="例如 12345"
                  spellcheck="false"
                  class="field-input mono"
                  :class="{ 'is-invalid': isSnInvalid(slave) }"
                />
              </div>

              <div class="col-topic">
                <input
                  v-model="slave.latencyPubTopic"
                  type="text"
                  :placeholder="`/ecat/sn${slave.sn.trim() || '0'}/latency`"
                  spellcheck="false"
                  class="field-input mono"
                />
              </div>

              <div class="col-pdo">
                <template v-if="compiledSlaveMap.get(slave.id)">
                  <button
                    type="button"
                    class="pdo-pill mono"
                    :class="{
                      'is-err':
                        compiledSlaveMap.get(slave.id)!.txOverflow ||
                        compiledSlaveMap.get(slave.id)!.rxOverflow ||
                        compiledSlaveMap.get(slave.id)!.diagnostics.some((d) => d.level === 'error'),
                      'is-warn':
                        !compiledSlaveMap.get(slave.id)!.diagnostics.some((d) => d.level === 'error') &&
                        compiledSlaveMap.get(slave.id)!.diagnostics.some((d) => d.level === 'warning'),
                      'is-ok': compiledSlaveMap.get(slave.id)!.diagnostics.length === 0,
                    }"
                    title="点击展开查看任务与 PDO 分布"
                    @click="expandedSlaves[slave.id] = !expandedSlaves[slave.id]"
                  >
                    <span>Tx {{ compiledSlaveMap.get(slave.id)!.txPdoUsed }}/{{ compiledSlaveMap.get(slave.id)!.moduleSpec.txPdoLimit }}</span>
                    <span class="pdo-sep">·</span>
                    <span>Rx {{ compiledSlaveMap.get(slave.id)!.rxPdoUsed }}/{{ compiledSlaveMap.get(slave.id)!.moduleSpec.rxPdoLimit }}</span>
                  </button>
                </template>
              </div>

              <div class="col-ops">
                <button
                  v-if="slaves.length > 1"
                  type="button"
                  class="btn btn-ghost btn-icon-sm"
                  :disabled="sIdx === 0"
                  title="上移"
                  @click="moveSlave(sIdx, -1)"
                >
                  ↑
                </button>
                <button
                  v-if="slaves.length > 1"
                  type="button"
                  class="btn btn-ghost btn-icon-sm"
                  :disabled="sIdx === slaves.length - 1"
                  title="下移"
                  @click="moveSlave(sIdx, 1)"
                >
                  ↓
                </button>
                <button
                  type="button"
                  class="btn btn-ghost btn-xs"
                  title="复制该从站"
                  @click="cloneSlave(slave)"
                >
                  复制
                </button>
                <button
                  type="button"
                  class="btn btn-danger-outline btn-xs"
                  @click="removeSlave(slave.id)"
                >
                  删除
                </button>
              </div>
            </div>

            <!-- Expanded Module Panel -->
            <div v-if="expandedSlaves[slave.id]" class="mod-expand-panel">
              <!-- HPM6E80 Restriction Alert -->
              <div v-if="MODULE_SPECS[slave.moduleType].firmwareNote" class="info-alert">
                <span class="info-icon">i</span>
                <span>{{ MODULE_SPECS[slave.moduleType].firmwareNote }}</span>
              </div>

              <!-- Quick Overflow Upgrade Hint -->
              <div
                v-if="
                  slave.moduleType === 0x03 &&
                  compiledSlaveMap.get(slave.id)?.txOverflow &&
                  (compiledSlaveMap.get(slave.id)?.txPdoUsed ?? 0) <= 112
                "
                class="overflow-hint"
              >
                <span>
                  当前 TxPDO 占用 {{ compiledSlaveMap.get(slave.id)!.txPdoUsed }} B，超过 H750 标准上限 (80 B)。
                </span>
                <button
                  type="button"
                  class="btn btn-primary btn-xs"
                  @click="upgradeToLargePdo(slave)"
                >
                  一键切换至 Large PDO V. (112B)
                </button>
              </div>

              <!-- Add Task Direct Bar (Reference signature UX!) -->
              <div class="el-divider is-left inner-divider">
                <span class="el-divider-label">添加任务 (Add Task)</span>
              </div>

              <div class="add-task-groups">
                <div class="add-task-row">
                  <span class="cat-badge is-sensor">RCs / Sensors</span>
                  <div class="task-btn-list">
                    <button
                      v-for="tid in SENSOR_TASK_IDS"
                      :key="tid"
                      type="button"
                      class="btn btn-sm task-add-btn"
                      :disabled="!isTaskAllowed(slave.moduleType, tid)"
                      :title="taskButtonTooltip(tid)"
                      @click="addTaskToSlave(slave, tid)"
                    >
                      {{ TASK_CATALOG[tid].name }}
                    </button>
                  </div>
                </div>

                <div class="add-task-row">
                  <span class="cat-badge is-actuator">Actuators</span>
                  <div class="task-btn-list">
                    <button
                      v-for="tid in ACTUATOR_TASK_IDS"
                      :key="tid"
                      type="button"
                      class="btn btn-sm task-add-btn"
                      :disabled="!isTaskAllowed(slave.moduleType, tid)"
                      :title="taskButtonTooltip(tid)"
                      @click="addTaskToSlave(slave, tid)"
                    >
                      {{ TASK_CATALOG[tid].name }}
                    </button>
                  </div>
                </div>
              </div>

              <!-- Live Compact PDO Bar (only when tasks exist) -->
              <div
                v-if="slave.tasks.length > 0 && compiledSlaveMap.get(slave.id)"
                class="inline-pdo-grid"
              >
                <PdoBar
                  label="TxPDO"
                  direction-hint="Slave → Master"
                  :used="compiledSlaveMap.get(slave.id)!.txPdoUsed"
                  :limit="compiledSlaveMap.get(slave.id)!.moduleSpec.txPdoLimit"
                  :slices="compiledSlaveMap.get(slave.id)!.txSlices"
                  compact
                  @select-task="(tid) => focusTaskInSlave(slave.id, tid)"
                />
                <PdoBar
                  label="RxPDO"
                  direction-hint="Master → Slave"
                  :used="compiledSlaveMap.get(slave.id)!.rxPdoUsed"
                  :limit="compiledSlaveMap.get(slave.id)!.moduleSpec.rxPdoLimit"
                  :slices="compiledSlaveMap.get(slave.id)!.rxSlices"
                  compact
                  @select-task="(tid) => focusTaskInSlave(slave.id, tid)"
                />
              </div>

              <!-- Module Task Detail Configuration Table -->
              <div class="el-divider is-left inner-divider">
                <span class="el-divider-label">
                  任务详情配置 (Task Configuration · {{ slave.tasks.length }})
                  <button
                    v-if="slave.tasks.length >= 2"
                    type="button"
                    class="btn btn-ghost btn-xs"
                    @click="toggleAllTasksForSlave(slave)"
                  >
                    {{ slave.tasks.some((t) => expandedTasks[t.id]) ? '全部收起' : '全部展开' }}
                  </button>
                </span>
              </div>

              <div v-if="slave.tasks.length === 0" class="task-empty">
                暂无任务，点击上方传感器或执行器按钮直接添加。
              </div>

              <div v-else class="task-table-wrap">
                <div class="task-table-head">
                  <span class="t-col-exp" />
                  <span class="t-col-slot">Slot</span>
                  <span class="t-col-type">任务类型 (Task Type)</span>
                  <span class="t-col-sum">配置摘要</span>
                  <span class="t-col-pdo">Tx / Rx</span>
                  <span class="t-col-ops">操作</span>
                </div>

                <div
                  v-for="(task, tIdx) in slave.tasks"
                  :key="task.id"
                  :id="`task-row-${task.id}`"
                  class="task-row-group"
                >
                  <div
                    class="task-row"
                    :class="{ 'is-expanded': expandedTasks[task.id] }"
                    @click="expandedTasks[task.id] = !expandedTasks[task.id]"
                  >
                    <span class="t-col-exp">
                      <svg
                        class="exp-chevron"
                        :class="{ 'is-open': expandedTasks[task.id] }"
                        width="13"
                        height="13"
                        viewBox="0 0 24 24"
                        fill="none"
                        stroke="currentColor"
                        stroke-width="2.2"
                      >
                        <polyline points="9 6 15 12 9 18" />
                      </svg>
                    </span>

                    <span class="t-col-slot mono">app_{{ tIdx + 1 }}</span>

                    <span class="t-col-type">
                      <span
                        class="task-dot"
                        :style="{ backgroundColor: TASK_CATALOG[task.typeId].color }"
                      />
                      <span class="task-name">{{ TASK_CATALOG[task.typeId].name }}</span>
                    </span>

                    <span class="t-col-sum mono">{{ describeTaskSummary(task) }}</span>

                    <span class="t-col-pdo mono">
                      <span v-if="getTaskPdoSizes(task).readLen > 0" class="pdo-tx-txt">
                        {{ getTaskPdoSizes(task).readLen }}B
                      </span>
                      <span v-else class="pdo-zero">—</span>
                      <span class="pdo-slash">/</span>
                      <span v-if="getTaskPdoSizes(task).writeLen > 0" class="pdo-rx-txt">
                        {{ getTaskPdoSizes(task).writeLen }}B
                      </span>
                      <span v-else class="pdo-zero">—</span>
                    </span>

                    <span class="t-col-ops" @click.stop>
                      <button
                        v-if="slave.tasks.length > 1"
                        type="button"
                        class="btn btn-ghost btn-icon-sm"
                        :disabled="tIdx === 0"
                        title="上移"
                        @click="moveTask(slave, tIdx, -1)"
                      >
                        ↑
                      </button>
                      <button
                        v-if="slave.tasks.length > 1"
                        type="button"
                        class="btn btn-ghost btn-icon-sm"
                        :disabled="tIdx === slave.tasks.length - 1"
                        title="下移"
                        @click="moveTask(slave, tIdx, 1)"
                      >
                        ↓
                      </button>
                      <button
                        type="button"
                        class="btn btn-danger-outline btn-xs"
                        @click="removeTask(slave, task.id)"
                      >
                        删除
                      </button>
                    </span>
                  </div>

                  <!-- Expanded Inline Task Form -->
                  <div v-if="expandedTasks[task.id]" class="task-expand-panel">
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
          </div>
        </div>
      </main>

      <!-- TAB 2: CONFIG GENERATOR -->
      <main v-else class="tab-body">
        <ConfigGenerator
          :compiled="compiled"
          :settings="settings"
          :export-mode="exportMode"
          @update:export-mode="(m) => (exportMode = m)"
          @jump-to="jumpToNode"
          @download="requestDownload"
        />
      </main>

      <!-- Minimal Footer -->
      <footer class="page-footer">
        <span>AIMEtherCAT-Rust TaskEditor</span>
        <span>·</span>
        <span>支持拖放 <code class="mono">config.yaml</code> 导入 · 自动本地保存 · <code class="mono">Ctrl+S</code> 快捷导出</span>
      </footer>
    </div>

    <!-- Global Drag Overlay -->
    <div v-if="dragOverlayVisible" class="drag-overlay">
      <div class="drag-box">
        <span class="drag-title">松开鼠标导入 config.yaml</span>
        <span class="drag-sub">自动解析所有从站与任务配置</span>
      </div>
    </div>

    <!-- Import Dialog -->
    <ImportYamlDialog
      :open="importDialogOpen"
      @close="importDialogOpen = false"
      @imported="handleImported"
    />

    <!-- Confirm Clear Dialog -->
    <Teleport to="body">
      <div v-if="confirmClearOpen" class="modal-backdrop" @click.self="confirmClearOpen = false">
        <div class="modal-window confirm-window">
          <div class="modal-header">
            <h3 class="modal-title">清空全部模块配置？</h3>
          </div>
          <div class="modal-body">
            <p class="confirm-text">
              将移除当前全部 {{ slaves.length }} 个从站与 {{ totalTasks }} 个任务配置，此操作不可撤销。
            </p>
          </div>
          <div class="modal-footer">
            <button type="button" class="btn btn-sm" @click="confirmClearOpen = false">取消</button>
            <button type="button" class="btn btn-danger-fill btn-sm" @click="confirmClearAll">
              确认清空
            </button>
          </div>
        </div>
      </div>
    </Teleport>

    <!-- Confirm Export With Errors Dialog -->
    <Teleport to="body">
      <div
        v-if="confirmExportErrOpen"
        class="modal-backdrop"
        @click.self="confirmExportErrOpen = false"
      >
        <div class="modal-window confirm-window">
          <div class="modal-header">
            <h3 class="modal-title">当前配置存在 {{ errorCount }} 处校验错误</h3>
          </div>
          <div class="modal-body">
            <p class="confirm-text">
              检测到 PDO 溢出、SN 冲突或模块限制错误。建议先查看诊断并修复后再导出，以免主站启动校验失败。
            </p>
          </div>
          <div class="modal-footer">
            <button
              type="button"
              class="btn btn-sm"
              @click="confirmExportErrOpen = false; activeTab = 'generator'"
            >
              查看错误详情
            </button>
            <button
              type="button"
              class="btn btn-primary btn-sm"
              @click="confirmExportErrOpen = false; doDownloadFile()"
            >
              仍然导出
            </button>
          </div>
        </div>
      </div>
    </Teleport>

    <ToastHost />
  </div>
</template>

<style scoped>
.page-shell {
  min-height: 100vh;
  background: var(--bg-page);
  color: var(--ink-primary);
}

.page-container {
  max-width: 980px;
  margin: 0 auto;
  padding: 26px 24px 64px;
}

/* Header */
.page-header {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 16px;
  flex-wrap: wrap;
  margin-bottom: 18px;
}

.title-block {
  display: flex;
  align-items: center;
  gap: 10px;
}

.page-title {
  margin: 0;
  font-size: 18px;
  font-weight: 700;
  color: var(--ink-primary);
  letter-spacing: -0.01em;
}

.header-actions {
  display: flex;
  align-items: center;
  gap: 8px;
  flex-wrap: wrap;
}

/* Preset Popover */
.popover-anchor {
  position: relative;
}

.popover-menu {
  position: absolute;
  top: calc(100% + 6px);
  right: 0;
  z-index: 60;
  width: 310px;
  padding: 6px;
  border-radius: var(--radius-md);
  border: 1px solid var(--border-default);
  background: var(--bg-panel);
  box-shadow: 0 10px 28px rgba(0, 0, 0, 0.12);
  display: flex;
  flex-direction: column;
  gap: 3px;
}

.popover-head {
  padding: 4px 8px 6px;
  font-size: 11.5px;
  font-weight: 600;
  color: var(--ink-muted);
  border-bottom: 1px solid var(--border-subtle);
  margin-bottom: 3px;
}

.preset-item {
  display: flex;
  flex-direction: column;
  gap: 3px;
  padding: 7px 9px;
  border: none;
  border-radius: var(--radius-sm);
  background: transparent;
  text-align: left;
  cursor: pointer;
  color: var(--ink-primary);
}

.preset-item:hover {
  background: var(--bg-hover);
}

.preset-top {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
}

.preset-name {
  font-size: 12.5px;
  font-weight: 600;
}

.preset-stat {
  font-size: 11px;
  color: var(--ink-muted);
  flex-shrink: 0;
}

.preset-desc {
  font-size: 11.5px;
  color: var(--ink-muted);
  line-height: 1.4;
}

/* Main 2-Tab Navigation */
.main-tabs {
  display: grid;
  grid-template-columns: 1fr 1fr;
  border-bottom: 2px solid var(--border-subtle);
  margin-bottom: 16px;
}

.main-tab {
  position: relative;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  gap: 8px;
  height: 42px;
  border: none;
  background: transparent;
  color: var(--ink-secondary);
  font-family: var(--font-sans);
  font-size: 14px;
  font-weight: 500;
  cursor: pointer;
  transition: color 0.14s ease;
}

.main-tab:hover {
  color: var(--accent);
}

.main-tab.is-active {
  color: var(--accent);
  font-weight: 600;
}

.main-tab.is-active::after {
  content: '';
  position: absolute;
  left: 0;
  right: 0;
  bottom: -2px;
  height: 2px;
  background: var(--accent);
}

.tab-pill {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  min-width: 20px;
  height: 20px;
  padding: 0 6px;
  border-radius: 99px;
  background: var(--accent-soft);
  color: var(--accent);
  font-size: 11.5px;
  font-weight: 600;
}

.tab-body {
  display: flex;
  flex-direction: column;
}

/* Add Module Bar */
.add-module-bar {
  display: flex;
  align-items: center;
  justify-content: center;
  flex-wrap: wrap;
  gap: 10px;
  margin-bottom: 8px;
}

.add-mod-btn {
  height: 36px;
  padding: 0 15px;
  gap: 8px;
  font-size: 13px;
}

.mod-cap {
  font-size: 11px;
  color: var(--ink-muted);
  padding: 2px 5px;
  border-radius: var(--radius-xs);
  background: var(--bg-header);
}

/* Empty State */
.empty-module-box {
  border: 1px dashed var(--border-default);
  border-radius: var(--radius-md);
  padding: 32px 20px;
  text-align: center;
  background: var(--bg-subtle);
  display: flex;
  flex-direction: column;
  align-items: center;
  gap: 14px;
}

.empty-msg {
  margin: 0;
  font-size: 13.5px;
  color: var(--ink-secondary);
}

.quick-presets {
  display: flex;
  align-items: center;
  justify-content: center;
  flex-wrap: wrap;
  gap: 6px;
}

.qp-lbl {
  font-size: 12px;
  color: var(--ink-muted);
}

/* Module Table */
.mod-table-wrap {
  border: 1px solid var(--border-subtle);
  border-radius: var(--radius-md);
  background: var(--bg-panel);
  overflow: hidden;
}

.mod-table-head,
.mod-row {
  display: grid;
  grid-template-columns: 28px minmax(140px, 1.25fr) minmax(88px, 0.72fr) minmax(120px, 1.05fr) auto auto;
  align-items: center;
  gap: 8px;
  padding: 0 10px;
}

.mod-table-head {
  height: 40px;
  background: var(--bg-header);
  border-bottom: 1px solid var(--border-subtle);
  font-size: 12.5px;
  font-weight: 600;
  color: var(--ink-muted);
}

.clear-all-btn {
  margin-left: auto;
}

.mod-row-group {
  border-bottom: 1px solid var(--border-subtle);
}

.mod-row-group:last-child {
  border-bottom: none;
}

.mod-row {
  min-height: 52px;
  padding-top: 8px;
  padding-bottom: 8px;
  background: var(--bg-panel);
  transition: background-color 0.12s ease;
}

.mod-row:hover {
  background: var(--bg-subtle);
}

.mod-row.is-expanded {
  background: var(--bg-subtle);
  border-bottom: 1px solid var(--border-subtle);
}

.exp-btn {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  width: 28px;
  height: 28px;
  border: none;
  border-radius: var(--radius-sm);
  background: transparent;
  color: var(--ink-muted);
  cursor: pointer;
}

.exp-btn:hover {
  background: var(--bg-hover);
  color: var(--accent);
}

.exp-chevron {
  transition: transform 0.16s ease;
}

.exp-chevron.is-open {
  transform: rotate(90deg);
  color: var(--accent);
}

.mod-type-select {
  font-size: 12.5px;
}

.col-ops {
  display: flex;
  align-items: center;
  justify-content: flex-end;
  gap: 4px;
}

/* Inline PDO Pill */
.pdo-pill {
  display: inline-flex;
  align-items: center;
  gap: 4px;
  padding: 4px 8px;
  border-radius: var(--radius-sm);
  border: 1px solid var(--border-subtle);
  background: var(--bg-subtle);
  font-size: 11px;
  font-weight: 500;
  cursor: pointer;
  white-space: nowrap;
}

.pdo-pill.is-ok {
  border-color: var(--ok-border);
  background: var(--ok-soft);
  color: var(--sensor-text);
}

.pdo-pill.is-warn {
  border-color: var(--warn-border);
  background: var(--warn-soft);
  color: var(--actuator-text);
}

.pdo-pill.is-err {
  border-color: var(--danger-border);
  background: var(--danger-soft);
  color: var(--danger);
}

.pdo-sep {
  opacity: 0.55;
}

/* Expanded Module Drawer */
.mod-expand-panel {
  padding: 14px 20px 18px 28px;
  background: var(--bg-panel);
  display: flex;
  flex-direction: column;
  gap: 10px;
}

.inner-divider {
  margin: 8px 0 6px;
}

.inner-divider:first-child {
  margin-top: 0;
}

.info-alert {
  display: flex;
  align-items: center;
  gap: 10px;
  padding: 9px 12px;
  border-radius: var(--radius-sm);
  background: var(--bg-header);
  border: 1px solid var(--border-subtle);
  color: var(--ink-secondary);
  font-size: 12.5px;
}

.info-icon {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  width: 17px;
  height: 17px;
  border-radius: 50%;
  background: var(--ink-muted);
  color: #ffffff;
  font-size: 11px;
  font-weight: 700;
  flex-shrink: 0;
}

.overflow-hint {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 10px;
  flex-wrap: wrap;
  padding: 8px 12px;
  border-radius: var(--radius-sm);
  border: 1px solid var(--danger-border);
  background: var(--danger-soft);
  color: var(--danger);
  font-size: 12.5px;
}

/* Add Task Direct Button Rows (fixes squished tag bug with flex-shrink: 0!) */
.add-task-groups {
  display: flex;
  flex-direction: column;
  gap: 8px;
}

.add-task-row {
  display: flex;
  align-items: flex-start;
  gap: 10px;
}

.cat-badge {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  height: 28px;
  min-width: 104px;
  padding: 0 10px;
  border-radius: var(--radius-sm);
  font-size: 12px;
  font-weight: 600;
  color: #ffffff;
  white-space: nowrap;
  flex-shrink: 0;
}

.cat-badge.is-sensor {
  background: var(--sensor-bg);
}

.cat-badge.is-actuator {
  background: var(--actuator-bg);
}

.task-btn-list {
  display: flex;
  flex-wrap: wrap;
  gap: 7px;
  flex: 1;
  min-width: 0;
}

.task-add-btn {
  font-size: 12.5px;
}

/* Compact Inline PDO Grid */
.inline-pdo-grid {
  display: grid;
  grid-template-columns: 1fr 1fr;
  gap: 14px;
  padding: 10px 12px;
  margin-top: 2px;
  border: 1px solid var(--border-subtle);
  border-radius: var(--radius-md);
  background: var(--bg-subtle);
}

/* Nested Task Table */
.task-empty {
  padding: 18px 14px;
  text-align: center;
  border: 1px dashed var(--border-subtle);
  border-radius: var(--radius-sm);
  color: var(--ink-muted);
  font-size: 12.5px;
}

.task-table-wrap {
  border: 1px solid var(--border-subtle);
  border-radius: var(--radius-sm);
  overflow: hidden;
}

.task-table-head,
.task-row {
  display: grid;
  grid-template-columns: 28px 62px minmax(145px, 1fr) minmax(160px, 1.4fr) 86px 104px;
  align-items: center;
  gap: 8px;
  padding: 0 10px;
}

.task-table-head {
  height: 34px;
  background: var(--bg-header);
  border-bottom: 1px solid var(--border-subtle);
  font-size: 12px;
  font-weight: 600;
  color: var(--ink-muted);
}

.task-row-group {
  border-bottom: 1px solid var(--border-subtle);
}

.task-row-group:last-child {
  border-bottom: none;
}

.task-row {
  min-height: 42px;
  padding-top: 6px;
  padding-bottom: 6px;
  cursor: pointer;
  background: var(--bg-panel);
  transition: background-color 0.1s ease;
}

.task-row:hover {
  background: var(--bg-hover);
}

.task-row.is-expanded {
  background: var(--bg-subtle);
  border-bottom: 1px solid var(--border-subtle);
}

.t-col-exp {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  color: var(--ink-muted);
}

.t-col-slot {
  font-size: 12px;
  color: var(--ink-muted);
}

.t-col-type {
  display: inline-flex;
  align-items: center;
  gap: 7px;
  min-width: 0;
}

.task-dot {
  width: 8px;
  height: 8px;
  border-radius: 2px;
  flex-shrink: 0;
}

.task-name {
  font-size: 13px;
  font-weight: 600;
  color: var(--ink-primary);
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.t-col-sum {
  font-size: 12px;
  color: var(--ink-muted);
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.t-col-pdo {
  font-size: 11.5px;
  white-space: nowrap;
}

.pdo-tx-txt {
  color: var(--tx-color);
  font-weight: 500;
}

.pdo-rx-txt {
  color: var(--rx-color);
  font-weight: 500;
}

.pdo-slash,
.pdo-zero {
  color: var(--ink-faint);
  margin: 0 2px;
}

.t-col-ops {
  display: flex;
  align-items: center;
  justify-content: flex-end;
  gap: 3px;
}

.task-expand-panel {
  padding: 12px 16px 14px;
  background: var(--bg-panel);
}

/* Footer */
.page-footer {
  margin-top: 36px;
  padding-top: 16px;
  border-top: 1px solid var(--border-subtle);
  display: flex;
  align-items: center;
  justify-content: center;
  gap: 8px;
  flex-wrap: wrap;
  font-size: 12px;
  color: var(--ink-faint);
}

/* Global Drag Overlay */
.drag-overlay {
  position: fixed;
  inset: 0;
  z-index: 95;
  background: var(--bg-overlay);
  display: flex;
  align-items: center;
  justify-content: center;
  pointer-events: none;
}

.drag-box {
  padding: 28px 44px;
  border-radius: var(--radius-lg);
  border: 2px dashed var(--accent);
  background: var(--bg-panel);
  display: flex;
  flex-direction: column;
  align-items: center;
  gap: 6px;
  box-shadow: 0 18px 40px rgba(0, 0, 0, 0.22);
}

.drag-title {
  font-size: 16px;
  font-weight: 600;
  color: var(--accent);
}

.drag-sub {
  font-size: 12.5px;
  color: var(--ink-muted);
}

/* Confirm Modals */
.confirm-window {
  max-width: 430px;
}

.confirm-text {
  margin: 0;
  font-size: 13px;
  color: var(--ink-secondary);
  line-height: 1.6;
}

.btn-danger-fill {
  background: var(--danger);
  border-color: var(--danger);
  color: #ffffff;
}

.btn-danger-fill:hover:not(:disabled) {
  background: var(--danger-hover);
  border-color: var(--danger-hover);
  color: #ffffff;
}

/* Responsive */
@media (max-width: 860px) {
  .mod-table-head {
    display: none;
  }

  .mod-row {
    grid-template-columns: 32px 1fr 1fr;
    gap: 8px;
    padding: 10px 12px;
  }

  .col-topic,
  .col-pdo,
  .col-ops {
    grid-column: 2 / -1;
  }

  .col-ops {
    justify-content: flex-start;
  }

  .inline-pdo-grid {
    grid-template-columns: 1fr;
  }

  .task-table-head {
    display: none;
  }

  .task-row {
    grid-template-columns: 24px 54px 1fr auto;
  }

  .t-col-sum,
  .t-col-pdo {
    grid-column: 2 / -1;
  }
}

@media (max-width: 600px) {
  .page-container {
    padding: 16px 14px 48px;
  }

  .add-task-row {
    flex-direction: column;
    gap: 6px;
  }

  .mod-expand-panel {
    padding: 12px;
  }
}
</style>
