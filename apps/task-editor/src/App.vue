<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, reactive, ref, watch } from 'vue'
import ImportYamlDialog from './components/ImportYamlDialog.vue'
import OutputInspector, { type OutputTab } from './components/OutputInspector.vue'
import PdoBar from './components/PdoBar.vue'
import TaskForm from './components/TaskForm.vue'
import TaskPickerModal from './components/TaskPickerModal.vue'
import ToastHost from './components/ToastHost.vue'
import { pushToast } from './composables/useToast'
import {
  MODULE_LIST,
  MODULE_SPECS,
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

type Selection =
  | { kind: 'master' }
  | { kind: 'slave'; slaveId: string }
  | { kind: 'task'; slaveId: string; taskId: string }

const theme = ref<'light' | 'dark'>('light')
const exportMode = ref<ExportMode>('rust-full')
const outputTab = ref<OutputTab>('yaml')
const showRightPane = ref(true)
const rightPaneWidth = ref(420)
const isResizing = ref(false)

const importDialogOpen = ref(false)
const confirmClearOpen = ref(false)
const presetMenuOpen = ref(false)
const addModuleMenuOpen = ref(false)
const taskPickerSlaveId = ref<string | null>(null)
const quickDropActive = ref(false)

const settings = reactive<TopologySettings>({
  interfaceName: 'enp2s0',
  cycleUs: 1000,
  watchdogTimeoutMs: 20,
  rtCpu: 2,
})

const slaves = ref<SlaveInstance[]>([])
const selection = ref<Selection>({ kind: 'master' })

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
      selection.value = { kind: 'slave', slaveId: slaves.value[0].id }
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
const cycleHz = computed(() => Math.round(1_000_000 / Math.max(settings.cycleUs || 1000, 1)))

const selectedSlaveId = computed(() =>
  selection.value.kind === 'master' ? null : selection.value.slaveId,
)
const selectedTaskId = computed(() =>
  selection.value.kind === 'task' ? selection.value.taskId : null,
)

const activeSlave = computed(() => {
  if (!selectedSlaveId.value) return null
  return slaves.value.find((s) => s.id === selectedSlaveId.value) ?? null
})

const activeSlaveIndex = computed(() => {
  if (!activeSlave.value) return -1
  return slaves.value.findIndex((s) => s.id === activeSlave.value!.id)
})

const activeCompiledSlave = computed(() => {
  if (!activeSlave.value) return null
  return compiledSlaveMap.value.get(activeSlave.value.id) ?? null
})

const activeTask = computed(() => {
  if (selection.value.kind !== 'task' || !activeSlave.value) return null
  const tid = selection.value.taskId
  return activeSlave.value.tasks.find((t) => t.id === tid) ?? null
})

const activeTaskIndex = computed(() => {
  if (!activeSlave.value || !activeTask.value) return -1
  return activeSlave.value.tasks.findIndex((t) => t.id === activeTask.value!.id)
})

const activeCompiledTask = computed(() => {
  if (!activeCompiledSlave.value || !activeTask.value) return null
  return activeCompiledSlave.value.tasks.find((t) => t.taskId === activeTask.value!.id) ?? null
})

const taskPickerSlave = computed(() => {
  if (!taskPickerSlaveId.value) return null
  return slaves.value.find((s) => s.id === taskPickerSlaveId.value) ?? null
})

const presetSummaries = computed(() =>
  PRESET_TEMPLATES.map((p) => {
    const built = p.build()
    const c = compileTopology(built.settings, built.slaves, 'rust-full')
    const modules = [...new Set(built.slaves.map((s) => MODULE_SPECS[s.moduleType].shortName))]
    const taskCount = built.slaves.reduce((acc, s) => acc + s.tasks.length, 0)
    const txTotal = c.slaves.reduce((acc, s) => acc + s.txPdoUsed, 0)
    const rxTotal = c.slaves.reduce((acc, s) => acc + s.rxPdoUsed, 0)
    return {
      id: p.id,
      name: p.name,
      desc: p.desc,
      slaveCount: built.slaves.length,
      taskCount,
      modules,
      txTotal,
      rxTotal,
    }
  }),
)

function moduleBadge(code: ModuleTypeCode): string {
  if (code === 0x04) return 'H750-L'
  if (code === 0x05) return '6E80'
  return 'H750'
}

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
  selection.value = { kind: 'slave', slaveId: slave.id }
  addModuleMenuOpen.value = false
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
  selection.value = { kind: 'slave', slaveId: copy.id }
  pushToast(`已克隆从站 sn${copy.sn}`, 'success')
}

function removeSlave(slaveId: string) {
  const idx = slaves.value.findIndex((s) => s.id === slaveId)
  slaves.value = slaves.value.filter((s) => s.id !== slaveId)
  if (selectedSlaveId.value === slaveId) {
    const next = slaves.value[idx] ?? slaves.value[idx - 1]
    selection.value = next ? { kind: 'slave', slaveId: next.id } : { kind: 'master' }
  }
}

function moveSlave(index: number, delta: -1 | 1) {
  const target = index + delta
  if (target < 0 || target >= slaves.value.length) return
  const arr = [...slaves.value]
  const [item] = arr.splice(index, 1)
  arr.splice(target, 0, item)
  slaves.value = arr
}

function openTaskPicker(slaveId: string) {
  taskPickerSlaveId.value = slaveId
}

function addTaskToSlave(slave: SlaveInstance, typeId: TaskTypeId) {
  const spec = MODULE_SPECS[slave.moduleType]
  if (spec.allowedTaskTypes && !spec.allowedTaskTypes.includes(typeId)) return
  const task = createDefaultTask(typeId, slave.sn, slave.tasks.length + 1, spec.forcedCanInst)
  slave.tasks.push(task)
  selection.value = { kind: 'task', slaveId: slave.id, taskId: task.id }
  taskPickerSlaveId.value = null
}

function removeTask(slave: SlaveInstance, taskId: string) {
  const idx = slave.tasks.findIndex((t) => t.id === taskId)
  slave.tasks = slave.tasks.filter((t) => t.id !== taskId)
  if (selectedTaskId.value === taskId) {
    const next = slave.tasks[idx] ?? slave.tasks[idx - 1]
    selection.value = next
      ? { kind: 'task', slaveId: slave.id, taskId: next.id }
      : { kind: 'slave', slaveId: slave.id }
  }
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
  selection.value = built.slaves[0]
    ? { kind: 'slave', slaveId: built.slaves[0].id }
    : { kind: 'master' }
  presetMenuOpen.value = false
  pushToast(`已载入预设：${preset.name}`, 'success')
}

function handleImported(payload: ImportedTopology) {
  Object.assign(settings, payload.settings)
  slaves.value = payload.slaves
  selection.value = payload.slaves[0]
    ? { kind: 'slave', slaveId: payload.slaves[0].id }
    : { kind: 'master' }
}

function handleQuickFileDrop(event: DragEvent) {
  quickDropActive.value = false
  const file = event.dataTransfer?.files?.[0]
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

function quickDownload() {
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

function confirmClearAll() {
  slaves.value = []
  selection.value = { kind: 'master' }
  confirmClearOpen.value = false
  pushToast('已清空拓扑配置', 'info')
}

function jumpToNode(slaveId: string | undefined, taskId?: string) {
  if (!slaveId) {
    selection.value = { kind: 'master' }
    return
  }
  const slave = slaves.value.find((s) => s.id === slaveId)
  if (!slave) return
  if (taskId && slave.tasks.some((t) => t.id === taskId)) {
    selection.value = { kind: 'task', slaveId, taskId }
  } else {
    selection.value = { kind: 'slave', slaveId }
  }
}

function toggleRtCpu() {
  settings.rtCpu = settings.rtCpu === null ? 2 : null
}

function stepTask(delta: -1 | 1) {
  if (!activeSlave.value || activeTaskIndex.value < 0) return
  const target = activeSlave.value.tasks[activeTaskIndex.value + delta]
  if (target) {
    selection.value = { kind: 'task', slaveId: activeSlave.value.id, taskId: target.id }
  }
}

// Right pane resize handle
function startResize(e: MouseEvent) {
  isResizing.value = true
  const startX = e.clientX
  const startW = rightPaneWidth.value

  const onMove = (ev: MouseEvent) => {
    const next = Math.min(680, Math.max(300, startW + (startX - ev.clientX)))
    rightPaneWidth.value = next
  }
  const onUp = () => {
    isResizing.value = false
    window.removeEventListener('mousemove', onMove)
    window.removeEventListener('mouseup', onUp)
  }
  window.addEventListener('mousemove', onMove)
  window.addEventListener('mouseup', onUp)
}

function onGlobalClick(e: MouseEvent) {
  const target = e.target as HTMLElement | null
  if (!target?.closest('.popover-anchor')) {
    presetMenuOpen.value = false
    addModuleMenuOpen.value = false
  }
}

function onGlobalKeydown(e: KeyboardEvent) {
  if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === 's') {
    e.preventDefault()
    quickDownload()
  } else if (e.key === 'Escape') {
    presetMenuOpen.value = false
    addModuleMenuOpen.value = false
    confirmClearOpen.value = false
  }
}

onMounted(() => {
  window.addEventListener('click', onGlobalClick)
  window.addEventListener('keydown', onGlobalKeydown)
})

onBeforeUnmount(() => {
  window.removeEventListener('click', onGlobalClick)
  window.removeEventListener('keydown', onGlobalKeydown)
})
</script>

<template>
  <div class="wb-shell" :class="{ 'is-resizing': isResizing }">
    <!-- Top Command Bar -->
    <header class="wb-topbar">
      <div class="topbar-left">
        <div class="brand-mark" @click="selection = { kind: 'master' }">
          <svg width="20" height="20" viewBox="0 0 24 24" fill="none" aria-hidden="true">
            <rect x="2" y="2" width="20" height="20" rx="4" fill="currentColor" class="mark-bg" />
            <path d="M7 8h4M7 12h10M7 16h6" stroke="#f97316" stroke-width="2" stroke-linecap="square" />
            <circle cx="16" cy="8" r="2" fill="#38bdf8" />
          </svg>
          <span class="brand-name">AIMEtherCAT</span>
          <span class="brand-sep">/</span>
          <span class="brand-app">TaskEditor</span>
        </div>

        <div class="topbar-divider" />

        <!-- Live Bus Telemetry -->
        <button
          type="button"
          class="telemetry-pill mono"
          title="编辑主站参数"
          @click="selection = { kind: 'master' }"
        >
          <span>{{ settings.interfaceName || 'enp2s0' }}</span>
          <span class="t-sep">·</span>
          <span>{{ settings.cycleUs }}µs ({{ cycleHz }}Hz)</span>
          <span class="t-sep">·</span>
          <span>{{ slaves.length }}S / {{ totalTasks }}T</span>
        </button>

        <!-- Health Pill -->
        <button
          v-if="slaves.length > 0"
          type="button"
          class="health-btn mono"
          :class="{
            'is-err': errorCount > 0,
            'is-warn': errorCount === 0 && warningCount > 0,
            'is-ok': errorCount === 0 && warningCount === 0,
          }"
          @click="showRightPane = true; outputTab = 'diagnostics'"
        >
          <span class="health-dot" />
          <span v-if="errorCount > 0">{{ errorCount }} 错误<template v-if="warningCount"> · {{ warningCount }} 警告</template></span>
          <span v-else-if="warningCount > 0">{{ warningCount }} 警告</span>
          <span v-else>校验通过</span>
        </button>
      </div>

      <div class="topbar-right">
        <!-- Preset Popover -->
        <div class="popover-anchor">
          <button
            type="button"
            class="btn"
            @click.stop="presetMenuOpen = !presetMenuOpen; addModuleMenuOpen = false"
          >
            预设拓扑
            <svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2">
              <polyline points="6 9 12 15 18 9" />
            </svg>
          </button>

          <div v-if="presetMenuOpen" class="popover-menu preset-menu">
            <div class="popover-caption">硬件预设模板</div>
            <button
              v-for="p in presetSummaries"
              :key="p.id"
              type="button"
              class="preset-opt"
              @click="applyPreset(p.id)"
            >
              <div class="preset-opt-top">
                <span class="preset-opt-name">{{ p.name }}</span>
                <span class="mono preset-opt-stat">{{ p.slaveCount }}S · {{ p.taskCount }}T</span>
              </div>
              <div class="preset-opt-desc">{{ p.desc }}</div>
            </button>
          </div>
        </div>

        <button type="button" class="btn" @click="importDialogOpen = true">导入 YAML</button>

        <button
          type="button"
          class="btn btn-primary"
          :disabled="slaves.length === 0"
          title="导出 config.yaml (Ctrl+S)"
          @click="quickDownload"
        >
          导出 config.yaml
        </button>

        <div class="topbar-divider" />

        <button
          type="button"
          class="btn btn-ghost btn-icon"
          :class="{ 'is-toggled': showRightPane }"
          :title="showRightPane ? '收起输出面板' : '展开输出面板'"
          @click="showRightPane = !showRightPane"
        >
          <svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8">
            <rect x="3" y="4" width="18" height="16" rx="2" />
            <line x1="15" y1="4" x2="15" y2="20" />
          </svg>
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

    <!-- 3-Pane Workbench Body -->
    <div class="wb-body">
      <!-- LEFT RAIL: Bus Topology Tree -->
      <aside class="wb-rail">
        <div class="rail-header">
          <span class="section-label">总线拓扑</span>
          <span class="mono rail-count">{{ slaves.length }} slaves</span>
        </div>

        <div class="rail-tree">
          <!-- Master Root Node -->
          <button
            type="button"
            class="tree-master"
            :class="{ 'is-selected': selection.kind === 'master' }"
            @click="selection = { kind: 'master' }"
          >
            <span class="node-icon master-icon">M</span>
            <div class="tree-master-info">
              <div class="tree-master-title">EtherCAT Master</div>
              <div class="tree-master-sub mono">{{ settings.interfaceName || 'enp2s0' }} · {{ cycleHz }} Hz</div>
            </div>
          </button>

          <!-- Daisy-Chain Slaves -->
          <div v-if="slaves.length > 0" class="daisy-chain">
            <div v-for="(slave, sIdx) in slaves" :key="slave.id" class="chain-branch">
              <!-- Slave Node -->
              <div
                class="tree-slave"
                :class="{
                  'is-selected': selection.kind === 'slave' && selection.slaveId === slave.id,
                  'has-err': compiledSlaveMap.get(slave.id)?.diagnostics.some((d) => d.level === 'error'),
                }"
                @click="selection = { kind: 'slave', slaveId: slave.id }"
              >
                <div class="slave-node-top">
                  <span class="mono slave-idx">#{{ sIdx }}</span>
                  <span class="mono slave-sn">sn{{ slave.sn || '—' }}</span>
                  <span class="slave-mod mono">{{ moduleBadge(slave.moduleType) }}</span>
                  <span
                    v-if="compiledSlaveMap.get(slave.id)?.diagnostics.some((d) => d.level === 'error')"
                    class="status-dot is-err"
                    title="存在校验错误"
                  />
                  <span
                    v-else-if="compiledSlaveMap.get(slave.id)?.diagnostics.some((d) => d.level === 'warning')"
                    class="status-dot is-warn"
                    title="存在警告"
                  />
                </div>

                <!-- Mini Tx/Rx Spark Bars -->
                <div v-if="compiledSlaveMap.get(slave.id)" class="mini-pdo">
                  <div class="mini-bar" :title="`TxPDO ${compiledSlaveMap.get(slave.id)!.txPdoUsed}/${compiledSlaveMap.get(slave.id)!.moduleSpec.txPdoLimit}B`">
                    <div
                      class="mini-fill is-tx"
                      :class="{ 'is-over': compiledSlaveMap.get(slave.id)!.txOverflow }"
                      :style="{
                        width: `${Math.min(100, (compiledSlaveMap.get(slave.id)!.txPdoUsed / compiledSlaveMap.get(slave.id)!.moduleSpec.txPdoLimit) * 100)}%`,
                      }"
                    />
                  </div>
                  <div class="mini-bar" :title="`RxPDO ${compiledSlaveMap.get(slave.id)!.rxPdoUsed}/${compiledSlaveMap.get(slave.id)!.moduleSpec.rxPdoLimit}B`">
                    <div
                      class="mini-fill is-rx"
                      :class="{ 'is-over': compiledSlaveMap.get(slave.id)!.rxOverflow }"
                      :style="{
                        width: `${Math.min(100, (compiledSlaveMap.get(slave.id)!.rxPdoUsed / compiledSlaveMap.get(slave.id)!.moduleSpec.rxPdoLimit) * 100)}%`,
                      }"
                    />
                  </div>
                </div>

                <!-- Hover Quick Actions -->
                <div class="node-hover-actions" @click.stop>
                  <button
                    type="button"
                    class="mini-act"
                    title="添加任务"
                    @click="openTaskPicker(slave.id)"
                  >
                    +
                  </button>
                  <button
                    type="button"
                    class="mini-act"
                    title="克隆从站"
                    @click="cloneSlave(slave)"
                  >
                    <svg width="11" height="11" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2">
                      <rect x="9" y="9" width="13" height="13" rx="2" />
                      <path d="M5 15H4a2 2 0 0 1-2-2V4a2 2 0 0 1 2-2h9a2 2 0 0 1 2 2v1" />
                    </svg>
                  </button>
                  <button
                    type="button"
                    class="mini-act is-del"
                    title="删除从站"
                    @click="removeSlave(slave.id)"
                  >
                    ×
                  </button>
                </div>
              </div>

              <!-- Nested Tasks -->
              <div class="tree-tasks">
                <div
                  v-for="(task, tIdx) in slave.tasks"
                  :key="task.id"
                  class="tree-task"
                  :class="{
                    'is-selected':
                      selection.kind === 'task' &&
                      selection.slaveId === slave.id &&
                      selection.taskId === task.id,
                  }"
                  @click="selection = { kind: 'task', slaveId: slave.id, taskId: task.id }"
                >
                  <span
                    class="task-tick"
                    :style="{ backgroundColor: TASK_CATALOG[task.typeId].color }"
                  />
                  <span class="mono task-app">app_{{ tIdx + 1 }}</span>
                  <span class="task-lbl">{{ TASK_CATALOG[task.typeId].shortLabel }}</span>
                  <span class="mono task-sz">
                    {{ getTaskPdoSizes(task).readLen }}/{{ getTaskPdoSizes(task).writeLen }}
                  </span>
                  <button
                    type="button"
                    class="task-del"
                    title="删除任务"
                    @click.stop="removeTask(slave, task.id)"
                  >
                    ×
                  </button>
                </div>

                <button
                  type="button"
                  class="tree-add-task"
                  @click="openTaskPicker(slave.id)"
                >
                  + 添加任务
                </button>
              </div>
            </div>
          </div>

          <div v-else class="rail-empty">
            暂无从站节点
          </div>
        </div>

        <!-- Rail Footer -->
        <div class="rail-footer">
          <div class="popover-anchor rail-add-anchor">
            <button
              type="button"
              class="btn rail-add-btn"
              @click.stop="addModuleMenuOpen = !addModuleMenuOpen; presetMenuOpen = false"
            >
              + 添加从站模块
            </button>

            <div v-if="addModuleMenuOpen" class="popover-menu add-mod-menu">
              <div class="popover-caption">选择通用从站硬件</div>
              <button
                v-for="mod in MODULE_LIST"
                :key="mod.code"
                type="button"
                class="mod-opt"
                @click="addModule(mod.code)"
              >
                <div class="mod-opt-top">
                  <span class="mod-opt-name">{{ mod.name }}</span>
                  <span class="mono mod-opt-code">0x0{{ mod.code }}</span>
                </div>
                <div class="mod-opt-meta mono">
                  Tx {{ mod.txPdoLimit }}B / Rx {{ mod.rxPdoLimit }}B · SW ≥ v{{ mod.minSwRev }}
                </div>
              </button>
            </div>
          </div>

          <button
            v-if="slaves.length > 0"
            type="button"
            class="btn btn-danger-ghost btn-icon"
            title="清空所有从站"
            @click="confirmClearOpen = true"
          >
            <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8">
              <polyline points="3 6 5 6 21 6" />
              <path d="M19 6l-1 14a2 2 0 0 1-2 2H8a2 2 0 0 1-2-2L5 6" />
              <path d="M10 11v6M14 11v6" />
            </svg>
          </button>
        </div>
      </aside>

      <!-- CENTER PANE: Precision Inspector -->
      <main class="wb-center">
        <!-- STATE A: Empty Bus Quick Start -->
        <div v-if="slaves.length === 0 && selection.kind === 'master'" class="center-inner quickstart">
          <div class="qs-header">
            <h1 class="qs-title">配置 EtherCAT 总线拓扑</h1>
            <p class="qs-sub">
              选择硬件预设、添加空白通用从站模块，或直接拖入已有的 <code class="mono">config.yaml</code> 开始编辑。
            </p>
          </div>

          <section class="qs-section">
            <div class="section-label">硬件预设模板</div>
            <div class="preset-grid">
              <button
                v-for="p in presetSummaries"
                :key="p.id"
                type="button"
                class="preset-card"
                @click="applyPreset(p.id)"
              >
                <div class="pc-head">
                  <span class="pc-name">{{ p.name }}</span>
                  <span class="chip mono">{{ p.slaveCount }}S · {{ p.taskCount }}T</span>
                </div>
                <p class="pc-desc">{{ p.desc }}</p>
                <div class="pc-foot mono">
                  <span>{{ p.modules.join(' + ') }}</span>
                  <span>Tx {{ p.txTotal }}B · Rx {{ p.rxTotal }}B</span>
                </div>
              </button>
            </div>
          </section>

          <section class="qs-section">
            <div class="section-label">从空白从站开始</div>
            <div class="module-grid">
              <button
                v-for="mod in MODULE_LIST"
                :key="mod.code"
                type="button"
                class="module-card"
                @click="addModule(mod.code)"
              >
                <div class="mc-top">
                  <span class="mc-name">{{ mod.name }}</span>
                  <span class="mono mc-code">0x0{{ mod.code }}</span>
                </div>
                <div class="mc-specs mono">
                  <span>TxPDO {{ mod.txPdoLimit }} B</span>
                  <span>RxPDO {{ mod.rxPdoLimit }} B</span>
                  <span>SW ≥ v{{ mod.minSwRev }}</span>
                </div>
                <div v-if="mod.allowedTaskTypes" class="mc-note">单路 CAN1 · 仅支持 DJI Motor</div>
              </button>
            </div>
          </section>

          <section class="qs-section">
            <div
              class="qs-dropzone"
              :class="{ 'is-dragging': quickDropActive }"
              @dragover.prevent="quickDropActive = true"
              @dragleave.prevent="quickDropActive = false"
              @drop.prevent="handleQuickFileDrop"
              @click="importDialogOpen = true"
            >
              <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8">
                <path d="M21 15v4a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2v-4" />
                <polyline points="17 8 12 3 7 8" />
                <line x1="12" y1="3" x2="12" y2="15" />
              </svg>
              <span>拖放已有 <code class="mono">config.yaml</code> 到此处，或点击导入粘贴</span>
            </div>
          </section>
        </div>

        <!-- STATE B: Master Settings & Bus Overview -->
        <div v-else-if="selection.kind === 'master'" class="center-inner">
          <div class="insp-head">
            <div>
              <div class="breadcrumb mono">Master</div>
              <h2 class="insp-title">主站运行参数与总线概览</h2>
            </div>
            <span class="chip mono">{{ exportMode === 'rust-full' ? 'AIMEtherCAT-Rust' : 'EcatV2 纯净模式' }}</span>
          </div>

          <section class="insp-card">
            <div class="card-head-row">
              <span class="section-label">传输与实时调度（Rust 完整模式输出）</span>
            </div>
            <div class="master-grid">
              <div class="f-col">
                <label class="f-lbl">网卡接口 <span class="mono f-key">interface</span></label>
                <input v-model="settings.interfaceName" type="text" placeholder="enp2s0" class="field-input mono" />
              </div>

              <div class="f-col">
                <label class="f-lbl">总线周期 <span class="mono f-key">cycle_us (µs)</span></label>
                <div class="cycle-input-row">
                  <input
                    v-model.number="settings.cycleUs"
                    type="number"
                    min="250"
                    max="10000"
                    step="250"
                    class="field-input mono"
                  />
                  <div class="cycle-presets">
                    <button
                      v-for="us in [250, 500, 1000, 2000]"
                      :key="us"
                      type="button"
                      class="cycle-chip mono"
                      :class="{ 'is-active': settings.cycleUs === us }"
                      @click="settings.cycleUs = us"
                    >
                      {{ us >= 1000 ? `${us / 1000}ms` : `${us}µs` }}
                    </button>
                  </div>
                </div>
              </div>

              <div class="f-col">
                <label class="f-lbl">看门狗超时 <span class="mono f-key">watchdog_timeout_ms</span></label>
                <input
                  v-model.number="settings.watchdogTimeoutMs"
                  type="number"
                  min="5"
                  max="1000"
                  step="5"
                  class="field-input mono"
                />
              </div>

              <div class="f-col">
                <label class="f-lbl">
                  <span>实时线程绑核 <span class="mono f-key">rt_cpu</span></span>
                  <button
                    type="button"
                    role="switch"
                    :aria-checked="settings.rtCpu !== null"
                    class="ui-switch"
                    :class="{ 'is-on': settings.rtCpu !== null }"
                    @click="toggleRtCpu"
                  />
                </label>
                <input
                  v-if="settings.rtCpu !== null"
                  v-model.number="settings.rtCpu"
                  type="number"
                  min="0"
                  max="64"
                  class="field-input mono"
                />
                <div v-else class="disabled-field mono">不绑定 CPU 核心</div>
              </div>
            </div>
          </section>

          <section class="insp-card">
            <div class="card-head-row">
              <span class="section-label">从站链路表 ({{ slaves.length }})</span>
              <button type="button" class="btn btn-xs" @click="addModule(0x03)">+ 添加 H750</button>
            </div>
            <div class="table-wrap">
              <table class="data-table">
                <thead>
                  <tr>
                    <th>#</th>
                    <th>SN</th>
                    <th>模块类型</th>
                    <th class="col-r">任务</th>
                    <th class="col-r">TxPDO</th>
                    <th class="col-r">RxPDO</th>
                    <th class="col-r">SDO</th>
                    <th class="col-r">状态</th>
                  </tr>
                </thead>
                <tbody>
                  <tr
                    v-for="(cs, idx) in compiled.slaves"
                    :key="cs.slaveId"
                    class="is-clickable"
                    @click="selection = { kind: 'slave', slaveId: cs.slaveId }"
                  >
                    <td class="mono c-muted">{{ idx }}</td>
                    <td class="mono c-strong">sn{{ cs.sn }}</td>
                    <td>{{ cs.moduleSpec.name }}</td>
                    <td class="mono col-r">{{ cs.taskCount }}</td>
                    <td class="mono col-r" :class="{ 'c-err': cs.txOverflow }">
                      {{ cs.txPdoUsed }}/{{ cs.moduleSpec.txPdoLimit }}B
                    </td>
                    <td class="mono col-r" :class="{ 'c-err': cs.rxOverflow }">
                      {{ cs.rxPdoUsed }}/{{ cs.moduleSpec.rxPdoLimit }}B
                    </td>
                    <td class="mono col-r">{{ cs.sdoLen }}B</td>
                    <td class="col-r">
                      <span
                        v-if="cs.diagnostics.some((d) => d.level === 'error')"
                        class="chip chip-danger"
                      >
                        Error
                      </span>
                      <span
                        v-else-if="cs.diagnostics.some((d) => d.level === 'warning')"
                        class="chip chip-warn"
                      >
                        Warn
                      </span>
                      <span v-else class="chip chip-ok">OK</span>
                    </td>
                  </tr>
                </tbody>
              </table>
            </div>
          </section>
        </div>

        <!-- STATE C: Slave Inspector -->
        <div v-else-if="selection.kind === 'slave' && activeSlave && activeCompiledSlave" class="center-inner">
          <div class="insp-head">
            <div>
              <div class="breadcrumb mono">
                <button type="button" class="crumb-link" @click="selection = { kind: 'master' }">Master</button>
                <span class="crumb-sep">/</span>
                <span>Slave #{{ activeSlaveIndex }}</span>
              </div>
              <h2 class="insp-title mono">
                sn{{ activeSlave.sn || '—' }}
                <span class="title-sub">{{ activeCompiledSlave.moduleSpec.name }}</span>
              </h2>
            </div>

            <div class="insp-actions">
              <button
                type="button"
                class="btn btn-xs"
                :disabled="activeSlaveIndex <= 0"
                title="上移从站顺序"
                @click="moveSlave(activeSlaveIndex, -1)"
              >
                ↑
              </button>
              <button
                type="button"
                class="btn btn-xs"
                :disabled="activeSlaveIndex >= slaves.length - 1"
                title="下移从站顺序"
                @click="moveSlave(activeSlaveIndex, 1)"
              >
                ↓
              </button>
              <button type="button" class="btn btn-xs" @click="cloneSlave(activeSlave)">克隆</button>
              <button type="button" class="btn btn-danger-ghost btn-xs" @click="removeSlave(activeSlave.id)">
                删除
              </button>
            </div>
          </div>

          <!-- Slave Identity Card -->
          <section class="insp-card">
            <div class="slave-meta-grid">
              <div class="f-col">
                <label class="f-lbl">硬件模块 <span class="mono f-key">module_type</span></label>
                <select
                  v-model.number="activeSlave.moduleType"
                  class="field-select"
                  @change="onModuleTypeChange(activeSlave, activeSlave.moduleType)"
                >
                  <option v-for="m in MODULE_LIST" :key="m.code" :value="m.code">
                    {{ m.name }} ({{ m.txPdoLimit }}/{{ m.rxPdoLimit }}B)
                  </option>
                </select>
              </div>

              <div class="f-col">
                <label class="f-lbl">序列号 <span class="mono f-key">0x1018:04 SN</span></label>
                <input
                  v-model="activeSlave.sn"
                  type="text"
                  placeholder="32-bit 十进制"
                  spellcheck="false"
                  class="field-input mono"
                />
              </div>

              <div class="f-col">
                <label class="f-lbl">RTT 延迟话题 <span class="mono f-key">latency_pub_topic</span></label>
                <input
                  v-model="activeSlave.latencyPubTopic"
                  type="text"
                  :placeholder="`/ecat/sn${activeSlave.sn || '0'}/latency`"
                  spellcheck="false"
                  class="field-input mono"
                />
              </div>
            </div>

            <div v-if="MODULE_SPECS[activeSlave.moduleType].firmwareNote" class="fw-banner">
              {{ MODULE_SPECS[activeSlave.moduleType].firmwareNote }}
            </div>
          </section>

          <!-- PDO Memory Layout -->
          <section class="insp-card">
            <div class="card-head-row">
              <span class="section-label">PDO 内存映射（点击分段跳转到对应任务）</span>
              <span class="mono card-stat">SDO {{ activeCompiledSlave.sdoLen }} B</span>
            </div>
            <div class="pdo-stack">
              <PdoBar
                label="TxPDO"
                direction-hint="Slave → Master 遥测"
                :used="activeCompiledSlave.txPdoUsed"
                :limit="activeCompiledSlave.moduleSpec.txPdoLimit"
                :slices="activeCompiledSlave.txSlices"
                @select-task="(tid) => (selection = { kind: 'task', slaveId: activeSlave!.id, taskId: tid })"
              />
              <PdoBar
                label="RxPDO"
                direction-hint="Master → Slave 控制"
                :used="activeCompiledSlave.rxPdoUsed"
                :limit="activeCompiledSlave.moduleSpec.rxPdoLimit"
                :slices="activeCompiledSlave.rxSlices"
                @select-task="(tid) => (selection = { kind: 'task', slaveId: activeSlave!.id, taskId: tid })"
              />
            </div>
          </section>

          <!-- Slave Tasks Table -->
          <section class="insp-card">
            <div class="card-head-row">
              <span class="section-label">任务列表 ({{ activeSlave.tasks.length }})</span>
              <button type="button" class="btn btn-primary btn-xs" @click="openTaskPicker(activeSlave.id)">
                + 添加任务
              </button>
            </div>

            <div v-if="activeSlave.tasks.length === 0" class="empty-inline">
              该从站尚未挂载任何任务，点击右上角「+ 添加任务」配置电机或传感器。
            </div>

            <div v-else class="table-wrap">
              <table class="data-table">
                <thead>
                  <tr>
                    <th>Slot</th>
                    <th>任务类型</th>
                    <th>硬件配置摘要</th>
                    <th class="col-r">TxPDO</th>
                    <th class="col-r">RxPDO</th>
                    <th class="col-r">SDO</th>
                    <th class="col-r">操作</th>
                  </tr>
                </thead>
                <tbody>
                  <tr
                    v-for="(task, tIdx) in activeSlave.tasks"
                    :key="task.id"
                    class="is-clickable"
                    @click="selection = { kind: 'task', slaveId: activeSlave.id, taskId: task.id }"
                  >
                    <td class="mono c-strong">
                      <span class="row-dot" :style="{ backgroundColor: TASK_CATALOG[task.typeId].color }" />
                      app_{{ tIdx + 1 }}
                    </td>
                    <td>
                      <span class="c-strong">{{ TASK_CATALOG[task.typeId].name }}</span>
                      <span class="mono c-faint code-gap">
                        0x{{ task.typeId.toString(16).toUpperCase().padStart(2, '0') }}
                      </span>
                    </td>
                    <td class="mono c-muted summary-cell">{{ describeTaskSummary(task) }}</td>
                    <td class="mono col-r">
                      <template v-if="activeCompiledSlave.tasks[tIdx]?.pdoReadLen">
                        {{ activeCompiledSlave.tasks[tIdx].pdoReadLen }}B
                      </template>
                      <span v-else class="c-faint">—</span>
                    </td>
                    <td class="mono col-r">
                      <template v-if="activeCompiledSlave.tasks[tIdx]?.pdoWriteLen">
                        {{ activeCompiledSlave.tasks[tIdx].pdoWriteLen }}B
                      </template>
                      <span v-else class="c-faint">—</span>
                    </td>
                    <td class="mono col-r c-muted">{{ activeCompiledSlave.tasks[tIdx]?.sdoBytesLen ?? 0 }}B</td>
                    <td class="col-r" @click.stop>
                      <div class="row-actions">
                        <button
                          type="button"
                          class="btn btn-ghost btn-xs"
                          :disabled="tIdx === 0"
                          title="上移"
                          @click="moveTask(activeSlave, tIdx, -1)"
                        >
                          ↑
                        </button>
                        <button
                          type="button"
                          class="btn btn-ghost btn-xs"
                          :disabled="tIdx === activeSlave.tasks.length - 1"
                          title="下移"
                          @click="moveTask(activeSlave, tIdx, 1)"
                        >
                          ↓
                        </button>
                        <button
                          type="button"
                          class="btn btn-danger-ghost btn-xs"
                          title="删除"
                          @click="removeTask(activeSlave, task.id)"
                        >
                          ×
                        </button>
                      </div>
                    </td>
                  </tr>
                </tbody>
              </table>
            </div>
          </section>
        </div>

        <!-- STATE D: Task Inspector -->
        <div
          v-else-if="selection.kind === 'task' && activeSlave && activeTask && activeCompiledTask"
          class="center-inner"
        >
          <div class="insp-head">
            <div>
              <div class="breadcrumb mono">
                <button type="button" class="crumb-link" @click="selection = { kind: 'master' }">Master</button>
                <span class="crumb-sep">/</span>
                <button
                  type="button"
                  class="crumb-link"
                  @click="selection = { kind: 'slave', slaveId: activeSlave.id }"
                >
                  sn{{ activeSlave.sn || '—' }} ({{ moduleBadge(activeSlave.moduleType) }})
                </button>
                <span class="crumb-sep">/</span>
                <span>app_{{ activeTaskIndex + 1 }}</span>
              </div>
              <h2 class="insp-title task-title-row">
                <span
                  class="title-swatch"
                  :style="{ backgroundColor: TASK_CATALOG[activeTask.typeId].color }"
                />
                <span>{{ TASK_CATALOG[activeTask.typeId].name }}</span>
                <span class="chip mono">
                  0x{{ activeTask.typeId.toString(16).toUpperCase().padStart(2, '0') }}
                </span>
              </h2>
            </div>

            <div class="insp-actions">
              <button
                type="button"
                class="btn btn-xs"
                :disabled="activeTaskIndex <= 0"
                title="上一个任务"
                @click="stepTask(-1)"
              >
                ← 上一个
              </button>
              <button
                type="button"
                class="btn btn-xs"
                :disabled="activeTaskIndex >= activeSlave.tasks.length - 1"
                title="下一个任务"
                @click="stepTask(1)"
              >
                下一个 →
              </button>
              <button
                type="button"
                class="btn btn-danger-ghost btn-xs"
                @click="removeTask(activeSlave, activeTask.id)"
              >
                删除任务
              </button>
            </div>
          </div>

          <!-- Byte Footprint Summary Bar -->
          <div class="footprint-strip mono">
            <div class="fp-item">
              <span class="fp-lbl">TxPDO</span>
              <span v-if="activeCompiledTask.pdoReadLen > 0" class="fp-val is-tx">
                [{{ activeCompiledTask.pdoReadOffset }}..{{ activeCompiledTask.pdoReadOffset + activeCompiledTask.pdoReadLen }})
                · {{ activeCompiledTask.pdoReadLen }} B
              </span>
              <span v-else class="fp-none">—</span>
            </div>
            <div class="fp-divider" />
            <div class="fp-item">
              <span class="fp-lbl">RxPDO</span>
              <span v-if="activeCompiledTask.pdoWriteLen > 0" class="fp-val is-rx">
                [{{ activeCompiledTask.pdoWriteOffset }}..{{ activeCompiledTask.pdoWriteOffset + activeCompiledTask.pdoWriteLen }})
                · {{ activeCompiledTask.pdoWriteLen }} B
              </span>
              <span v-else class="fp-none">—</span>
            </div>
            <div class="fp-divider" />
            <div class="fp-item">
              <span class="fp-lbl">SDO</span>
              <span class="fp-val">
                [0x{{ activeCompiledTask.sdoOffset.toString(16).toUpperCase().padStart(2, '0') }}..+{{ activeCompiledTask.sdoBytesLen }}B)
              </span>
            </div>
            <div class="fp-spacer" />
            <button
              type="button"
              class="btn btn-ghost btn-xs"
              @click="showRightPane = true; outputTab = 'sdo'"
            >
              定位 SDO 字节 →
            </button>
          </div>

          <!-- Task Form Card -->
          <section class="insp-card">
            <TaskForm
              :task="activeTask"
              :slave-sn="activeSlave.sn"
              :app-index="activeTaskIndex + 1"
              :module-type="activeSlave.moduleType"
            />
          </section>
        </div>
      </main>

      <!-- Resize Handle -->
      <div
        v-if="showRightPane"
        class="resize-handle"
        title="拖动调整右侧面板宽度"
        @mousedown="startResize"
      />

      <!-- RIGHT PANE: Live YAML / SDO Hex / Diagnostics -->
      <div
        v-if="showRightPane"
        class="wb-right"
        :style="{ width: `${rightPaneWidth}px` }"
      >
        <OutputInspector
          :compiled="compiled"
          :export-mode="exportMode"
          :active-tab="outputTab"
          :selected-slave-id="selectedSlaveId"
          :selected-task-id="selectedTaskId"
          @update:export-mode="(m) => (exportMode = m)"
          @update:active-tab="(t) => (outputTab = t)"
          @jump-to="jumpToNode"
          @download="quickDownload"
        />
      </div>
    </div>

    <!-- Modals & Toasts -->
    <ImportYamlDialog
      :open="importDialogOpen"
      @close="importDialogOpen = false"
      @imported="handleImported"
    />

    <TaskPickerModal
      v-if="taskPickerSlave"
      :open="Boolean(taskPickerSlave)"
      :module-type="taskPickerSlave.moduleType"
      :slave-sn="taskPickerSlave.sn"
      @close="taskPickerSlaveId = null"
      @pick="(tid) => addTaskToSlave(taskPickerSlave!, tid)"
    />

    <Teleport to="body">
      <div v-if="confirmClearOpen" class="modal-backdrop" @click.self="confirmClearOpen = false">
        <div class="modal-window confirm-window">
          <div class="modal-header">
            <h3 class="modal-title">清空当前拓扑？</h3>
          </div>
          <div class="modal-body">
            <p class="confirm-text">
              将移除全部 {{ slaves.length }} 个从站与 {{ totalTasks }} 个任务配置，此操作不可撤销。
            </p>
          </div>
          <div class="modal-footer">
            <button type="button" class="btn" @click="confirmClearOpen = false">取消</button>
            <button type="button" class="btn btn-danger-solid" @click="confirmClearAll">确认清空</button>
          </div>
        </div>
      </div>
    </Teleport>

    <ToastHost />
  </div>
</template>

<style scoped>
.wb-shell {
  height: 100vh;
  display: flex;
  flex-direction: column;
  overflow: hidden;
  background: var(--bg-canvas);
}

.wb-shell.is-resizing {
  user-select: none;
  cursor: col-resize;
}

/* ==========================================================================
   Top Command Bar
   ========================================================================== */

.wb-topbar {
  height: var(--topbar-h);
  flex-shrink: 0;
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 12px;
  padding: 0 12px;
  background: var(--bg-panel);
  border-bottom: 1px solid var(--border-subtle);
  z-index: 30;
}

.topbar-left,
.topbar-right {
  display: flex;
  align-items: center;
  gap: 8px;
  min-width: 0;
}

.brand-mark {
  display: inline-flex;
  align-items: center;
  gap: 7px;
  cursor: pointer;
  user-select: none;
}

.mark-bg {
  color: #11141a;
}

[data-theme='dark'] .mark-bg {
  color: #1e2636;
}

.brand-name {
  font-size: 13px;
  font-weight: 700;
  letter-spacing: -0.01em;
  color: var(--ink-primary);
}

.brand-sep {
  color: var(--ink-faint);
  font-size: 13px;
}

.brand-app {
  font-size: 12.5px;
  font-weight: 500;
  color: var(--ink-secondary);
}

.topbar-divider {
  width: 1px;
  height: 16px;
  background: var(--border-subtle);
  flex-shrink: 0;
}

.telemetry-pill {
  display: inline-flex;
  align-items: center;
  gap: 5px;
  height: 24px;
  padding: 0 8px;
  border-radius: var(--radius-xs);
  border: 1px solid var(--border-subtle);
  background: var(--bg-subtle);
  color: var(--ink-secondary);
  font-size: 11px;
  cursor: pointer;
  white-space: nowrap;
}

.telemetry-pill:hover {
  border-color: var(--border-strong);
  color: var(--ink-primary);
}

.t-sep {
  color: var(--ink-faint);
}

.health-btn {
  display: inline-flex;
  align-items: center;
  gap: 5px;
  height: 24px;
  padding: 0 8px;
  border-radius: var(--radius-xs);
  border: 1px solid transparent;
  font-size: 11px;
  font-weight: 500;
  cursor: pointer;
  white-space: nowrap;
}

.health-btn.is-ok {
  color: var(--ok);
  background: var(--ok-soft);
  border-color: var(--ok-border);
}

.health-btn.is-warn {
  color: var(--warn);
  background: var(--warn-soft);
  border-color: var(--warn-border);
}

.health-btn.is-err {
  color: var(--danger);
  background: var(--danger-soft);
  border-color: var(--danger-border);
}

.health-dot {
  width: 6px;
  height: 6px;
  border-radius: 50%;
  background: currentColor;
}

.btn-icon.is-toggled {
  background: var(--bg-active);
  color: var(--accent);
}

/* Popovers */
.popover-anchor {
  position: relative;
}

.popover-menu {
  position: absolute;
  top: calc(100% + 6px);
  right: 0;
  z-index: 60;
  min-width: 310px;
  padding: 6px;
  border-radius: var(--radius-md);
  border: 1px solid var(--border-default);
  background: var(--bg-panel);
  box-shadow: 0 12px 32px rgba(0, 0, 0, 0.16);
  display: flex;
  flex-direction: column;
  gap: 3px;
}

.popover-caption {
  padding: 4px 8px 5px;
  font-size: 10.5px;
  font-weight: 600;
  letter-spacing: 0.04em;
  text-transform: uppercase;
  color: var(--ink-muted);
}

.preset-opt,
.mod-opt {
  display: flex;
  flex-direction: column;
  gap: 2px;
  padding: 7px 8px;
  border: none;
  border-radius: var(--radius-sm);
  background: transparent;
  text-align: left;
  cursor: pointer;
  width: 100%;
}

.preset-opt:hover,
.mod-opt:hover {
  background: var(--bg-hover);
}

.preset-opt-top,
.mod-opt-top {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
}

.preset-opt-name,
.mod-opt-name {
  font-size: 12px;
  font-weight: 600;
  color: var(--ink-primary);
}

.preset-opt-stat,
.mod-opt-code {
  font-size: 11px;
  color: var(--ink-muted);
}

.preset-opt-desc,
.mod-opt-meta {
  font-size: 11px;
  color: var(--ink-muted);
  line-height: 1.35;
}

/* ==========================================================================
   3-Pane Layout
   ========================================================================== */

.wb-body {
  flex: 1;
  min-height: 0;
  display: flex;
  overflow: hidden;
}

/* Left Topology Rail */
.wb-rail {
  width: 268px;
  flex-shrink: 0;
  display: flex;
  flex-direction: column;
  background: var(--bg-panel);
  border-right: 1px solid var(--border-subtle);
  min-height: 0;
}

.rail-header {
  height: 38px;
  padding: 0 12px;
  display: flex;
  align-items: center;
  justify-content: space-between;
  border-bottom: 1px solid var(--border-subtle);
  flex-shrink: 0;
}

.rail-count {
  font-size: 11px;
  color: var(--ink-muted);
}

.rail-tree {
  flex: 1;
  overflow-y: auto;
  padding: 10px 8px;
  display: flex;
  flex-direction: column;
  gap: 6px;
}

.tree-master {
  display: flex;
  align-items: center;
  gap: 9px;
  width: 100%;
  padding: 7px 9px;
  border-radius: var(--radius-sm);
  border: 1px solid var(--border-subtle);
  background: var(--bg-subtle);
  text-align: left;
  cursor: pointer;
  transition: border-color 0.12s ease, background-color 0.12s ease;
}

.tree-master:hover {
  border-color: var(--border-strong);
}

.tree-master.is-selected {
  border-color: var(--accent);
  background: var(--accent-soft);
}

.node-icon {
  width: 22px;
  height: 22px;
  border-radius: var(--radius-xs);
  display: flex;
  align-items: center;
  justify-content: center;
  font-family: var(--font-mono);
  font-size: 11px;
  font-weight: 700;
  flex-shrink: 0;
}

.master-icon {
  background: var(--ink-primary);
  color: var(--bg-panel);
}

.tree-master-info {
  min-width: 0;
}

.tree-master-title {
  font-size: 12px;
  font-weight: 600;
  color: var(--ink-primary);
}

.tree-master-sub {
  font-size: 10.5px;
  color: var(--ink-muted);
}

/* Daisy-chain tree connector */
.daisy-chain {
  position: relative;
  margin-left: 11px;
  padding-left: 11px;
  border-left: 1px solid var(--border-default);
  display: flex;
  flex-direction: column;
  gap: 8px;
}

.chain-branch {
  position: relative;
  display: flex;
  flex-direction: column;
  gap: 2px;
}

.chain-branch::before {
  content: '';
  position: absolute;
  left: -11px;
  top: 14px;
  width: 11px;
  height: 1px;
  background: var(--border-default);
}

.tree-slave {
  position: relative;
  padding: 7px 8px;
  border-radius: var(--radius-sm);
  border: 1px solid var(--border-subtle);
  background: var(--bg-panel);
  cursor: pointer;
  display: flex;
  flex-direction: column;
  gap: 5px;
  transition: border-color 0.12s ease, background-color 0.12s ease;
}

.tree-slave:hover {
  border-color: var(--border-strong);
  background: var(--bg-hover);
}

.tree-slave.is-selected {
  border-color: var(--accent);
  background: var(--accent-soft);
}

.tree-slave.has-err {
  border-color: var(--danger-border);
}

.slave-node-top {
  display: flex;
  align-items: center;
  gap: 5px;
  min-width: 0;
}

.slave-idx {
  font-size: 10.5px;
  font-weight: 600;
  color: var(--ink-muted);
}

.slave-sn {
  font-size: 12px;
  font-weight: 600;
  color: var(--ink-primary);
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.slave-mod {
  margin-left: auto;
  font-size: 10px;
  padding: 1px 4px;
  border-radius: 2px;
  background: var(--bg-subtle);
  border: 1px solid var(--border-subtle);
  color: var(--ink-secondary);
}

.status-dot {
  width: 6px;
  height: 6px;
  border-radius: 50%;
  flex-shrink: 0;
}

.status-dot.is-err {
  background: var(--danger);
}

.status-dot.is-warn {
  background: var(--warn);
}

.mini-pdo {
  display: grid;
  grid-template-columns: 1fr 1fr;
  gap: 4px;
}

.mini-bar {
  height: 3px;
  border-radius: 2px;
  background: var(--border-subtle);
  overflow: hidden;
}

.mini-fill {
  height: 100%;
  border-radius: 2px;
}

.mini-fill.is-tx {
  background: var(--tx-color);
}

.mini-fill.is-rx {
  background: var(--rx-color);
}

.mini-fill.is-over {
  background: var(--danger);
}

.node-hover-actions {
  position: absolute;
  top: 4px;
  right: 4px;
  display: none;
  align-items: center;
  gap: 2px;
  padding: 1px;
  border-radius: var(--radius-xs);
  background: var(--bg-panel);
  border: 1px solid var(--border-subtle);
}

.tree-slave:hover .node-hover-actions {
  display: inline-flex;
}

.mini-act {
  width: 19px;
  height: 19px;
  border: none;
  border-radius: 2px;
  background: transparent;
  color: var(--ink-secondary);
  font-size: 12px;
  line-height: 1;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  cursor: pointer;
}

.mini-act:hover {
  background: var(--bg-hover);
  color: var(--ink-primary);
}

.mini-act.is-del:hover {
  background: var(--danger-soft);
  color: var(--danger);
}

/* Nested tasks */
.tree-tasks {
  margin-left: 10px;
  padding-left: 8px;
  border-left: 1px solid var(--border-subtle);
  display: flex;
  flex-direction: column;
  gap: 1px;
}

.tree-task {
  display: flex;
  align-items: center;
  gap: 6px;
  height: 27px;
  padding: 0 6px;
  border-radius: var(--radius-xs);
  cursor: pointer;
  color: var(--ink-secondary);
  font-size: 11.5px;
  transition: background-color 0.1s ease, color 0.1s ease;
}

.tree-task:hover {
  background: var(--bg-hover);
  color: var(--ink-primary);
}

.tree-task.is-selected {
  background: var(--accent-soft);
  color: var(--ink-primary);
  font-weight: 500;
}

.task-tick {
  width: 3px;
  height: 11px;
  border-radius: 1px;
  flex-shrink: 0;
}

.task-app {
  font-size: 10.5px;
  color: var(--ink-muted);
  flex-shrink: 0;
}

.task-lbl {
  flex: 1;
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.task-sz {
  font-size: 10px;
  color: var(--ink-faint);
}

.task-del {
  display: none;
  width: 16px;
  height: 16px;
  border: none;
  border-radius: 2px;
  background: transparent;
  color: var(--ink-muted);
  cursor: pointer;
  font-size: 12px;
  line-height: 1;
  padding: 0;
}

.tree-task:hover .task-sz {
  display: none;
}

.tree-task:hover .task-del {
  display: inline-flex;
  align-items: center;
  justify-content: center;
}

.task-del:hover {
  background: var(--danger-soft);
  color: var(--danger);
}

.tree-add-task {
  height: 24px;
  padding: 0 7px;
  border: none;
  border-radius: var(--radius-xs);
  background: transparent;
  color: var(--ink-muted);
  font-family: var(--font-sans);
  font-size: 11px;
  text-align: left;
  cursor: pointer;
}

.tree-add-task:hover {
  background: var(--bg-hover);
  color: var(--accent);
}

.rail-empty {
  padding: 18px 10px;
  text-align: center;
  font-size: 11.5px;
  color: var(--ink-faint);
}

.rail-footer {
  padding: 8px;
  border-top: 1px solid var(--border-subtle);
  display: flex;
  align-items: center;
  gap: 6px;
  flex-shrink: 0;
}

.rail-add-anchor {
  flex: 1;
}

.rail-add-btn {
  width: 100%;
}

.add-mod-menu {
  top: auto;
  bottom: calc(100% + 6px);
  left: 0;
  right: auto;
  min-width: 280px;
}

/* ==========================================================================
   Center Inspector Pane
   ========================================================================== */

.wb-center {
  flex: 1;
  min-width: 0;
  overflow-y: auto;
  background: var(--bg-canvas);
}

.center-inner {
  max-width: 860px;
  margin: 0 auto;
  padding: 20px 24px 48px;
  display: flex;
  flex-direction: column;
  gap: 16px;
}

/* Quickstart Empty State */
.quickstart {
  padding-top: 28px;
  gap: 22px;
}

.qs-header {
  display: flex;
  flex-direction: column;
  gap: 4px;
}

.qs-title {
  margin: 0;
  font-size: 18px;
  font-weight: 600;
  letter-spacing: -0.015em;
  color: var(--ink-primary);
}

.qs-sub {
  margin: 0;
  font-size: 12.5px;
  color: var(--ink-muted);
}

.qs-section {
  display: flex;
  flex-direction: column;
  gap: 9px;
}

.preset-grid {
  display: grid;
  grid-template-columns: repeat(auto-fill, minmax(310px, 1fr));
  gap: 10px;
}

.preset-card {
  display: flex;
  flex-direction: column;
  gap: 7px;
  padding: 13px 14px;
  border-radius: var(--radius-md);
  border: 1px solid var(--border-subtle);
  background: var(--bg-panel);
  text-align: left;
  cursor: pointer;
  transition: border-color 0.12s ease, background-color 0.12s ease;
}

.preset-card:hover {
  border-color: var(--accent);
  background: var(--bg-hover);
}

.pc-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
}

.pc-name {
  font-size: 13px;
  font-weight: 600;
  color: var(--ink-primary);
}

.pc-desc {
  margin: 0;
  font-size: 12px;
  color: var(--ink-secondary);
  line-height: 1.45;
}

.pc-foot {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
  padding-top: 7px;
  border-top: 1px solid var(--border-subtle);
  font-size: 11px;
  color: var(--ink-muted);
}

.module-grid {
  display: grid;
  grid-template-columns: repeat(auto-fill, minmax(220px, 1fr));
  gap: 10px;
}

.module-card {
  display: flex;
  flex-direction: column;
  gap: 7px;
  padding: 12px 13px;
  border-radius: var(--radius-md);
  border: 1px solid var(--border-subtle);
  background: var(--bg-panel);
  text-align: left;
  cursor: pointer;
  transition: border-color 0.12s ease, background-color 0.12s ease;
}

.module-card:hover {
  border-color: var(--accent);
  background: var(--bg-hover);
}

.mc-top {
  display: flex;
  align-items: flex-start;
  justify-content: space-between;
  gap: 6px;
}

.mc-name {
  font-size: 12.5px;
  font-weight: 600;
  color: var(--ink-primary);
  line-height: 1.3;
}

.mc-code {
  font-size: 11px;
  color: var(--ink-muted);
  flex-shrink: 0;
}

.mc-specs {
  display: flex;
  flex-wrap: wrap;
  gap: 6px 10px;
  font-size: 11px;
  color: var(--ink-secondary);
}

.mc-note {
  font-size: 11px;
  color: var(--warn);
}

.qs-dropzone {
  display: flex;
  align-items: center;
  justify-content: center;
  gap: 8px;
  padding: 16px;
  border-radius: var(--radius-md);
  border: 1px dashed var(--border-strong);
  background: var(--bg-panel);
  color: var(--ink-secondary);
  font-size: 12.5px;
  cursor: pointer;
  transition: border-color 0.12s ease, background-color 0.12s ease, color 0.12s ease;
}

.qs-dropzone:hover,
.qs-dropzone.is-dragging {
  border-color: var(--accent);
  background: var(--accent-soft);
  color: var(--accent);
}

/* Inspector Headers & Cards */
.insp-head {
  display: flex;
  align-items: flex-end;
  justify-content: space-between;
  flex-wrap: wrap;
  gap: 10px;
}

.breadcrumb {
  display: flex;
  align-items: center;
  gap: 5px;
  font-size: 11px;
  color: var(--ink-muted);
  margin-bottom: 3px;
}

.crumb-link {
  border: none;
  padding: 0;
  background: transparent;
  color: var(--ink-muted);
  font-family: inherit;
  font-size: inherit;
  cursor: pointer;
}

.crumb-link:hover {
  color: var(--accent);
  text-decoration: underline;
}

.crumb-sep {
  color: var(--ink-faint);
}

.insp-title {
  margin: 0;
  font-size: 16px;
  font-weight: 600;
  letter-spacing: -0.01em;
  color: var(--ink-primary);
  display: flex;
  align-items: center;
  gap: 8px;
  flex-wrap: wrap;
}

.title-sub {
  font-family: var(--font-sans);
  font-size: 13px;
  font-weight: 400;
  color: var(--ink-muted);
}

.title-swatch {
  width: 4px;
  height: 16px;
  border-radius: 1px;
}

.insp-actions {
  display: flex;
  align-items: center;
  gap: 6px;
}

.insp-card {
  background: var(--bg-panel);
  border: 1px solid var(--border-subtle);
  border-radius: var(--radius-md);
  padding: 15px 16px;
  display: flex;
  flex-direction: column;
  gap: 12px;
}

.card-head-row {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 10px;
}

.card-stat {
  font-size: 11.5px;
  color: var(--ink-muted);
}

/* Forms inside Master/Slave cards */
.master-grid,
.slave-meta-grid {
  display: grid;
  grid-template-columns: repeat(auto-fill, minmax(220px, 1fr));
  gap: 12px 16px;
}

.f-col {
  display: flex;
  flex-direction: column;
  gap: 5px;
}

.f-lbl {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 6px;
  font-size: 12px;
  font-weight: 500;
  color: var(--ink-secondary);
}

.f-key {
  font-size: 10.5px;
  font-weight: 400;
  color: var(--ink-muted);
}

.cycle-input-row {
  display: flex;
  flex-direction: column;
  gap: 6px;
}

.cycle-presets {
  display: flex;
  gap: 4px;
}

.cycle-chip {
  flex: 1;
  height: 22px;
  border: 1px solid var(--border-subtle);
  border-radius: var(--radius-xs);
  background: var(--bg-subtle);
  color: var(--ink-muted);
  font-size: 10.5px;
  cursor: pointer;
}

.cycle-chip:hover {
  border-color: var(--border-strong);
  color: var(--ink-primary);
}

.cycle-chip.is-active {
  border-color: var(--accent);
  background: var(--accent-soft);
  color: var(--accent);
  font-weight: 600;
}

.disabled-field {
  height: 30px;
  padding: 0 9px;
  border: 1px dashed var(--border-default);
  border-radius: var(--radius-sm);
  background: var(--bg-subtle);
  color: var(--ink-muted);
  font-size: 11.5px;
  display: flex;
  align-items: center;
}

.fw-banner {
  padding: 8px 10px;
  border-radius: var(--radius-sm);
  border: 1px solid var(--warn-border);
  background: var(--warn-soft);
  color: var(--warn);
  font-size: 12px;
}

.pdo-stack {
  display: flex;
  flex-direction: column;
  gap: 14px;
}

/* Data Tables */
.table-wrap {
  overflow-x: auto;
  margin: 0 -16px -15px;
  border-top: 1px solid var(--border-subtle);
}

.data-table {
  width: 100%;
  border-collapse: collapse;
  font-size: 12px;
}

.data-table th {
  text-align: left;
  padding: 8px 12px;
  font-size: 11px;
  font-weight: 600;
  color: var(--ink-muted);
  background: var(--bg-subtle);
  border-bottom: 1px solid var(--border-subtle);
  white-space: nowrap;
}

.data-table td {
  padding: 8px 12px;
  border-bottom: 1px solid var(--border-subtle);
  vertical-align: middle;
}

.data-table tr:last-child td {
  border-bottom: none;
}

.data-table tbody tr.is-clickable {
  cursor: pointer;
}

.data-table tbody tr.is-clickable:hover {
  background: var(--bg-hover);
}

.col-r {
  text-align: right;
}

.c-strong {
  font-weight: 600;
  color: var(--ink-primary);
}

.c-muted {
  color: var(--ink-secondary);
}

.c-faint {
  color: var(--ink-faint);
}

.c-err {
  color: var(--danger);
  font-weight: 600;
}

.row-dot {
  display: inline-block;
  width: 7px;
  height: 7px;
  border-radius: 1px;
  margin-right: 6px;
  vertical-align: middle;
}

.code-gap {
  margin-left: 5px;
  font-size: 11px;
}

.summary-cell {
  font-size: 11.5px;
}

.row-actions {
  display: inline-flex;
  align-items: center;
  gap: 2px;
}

.empty-inline {
  padding: 20px;
  text-align: center;
  font-size: 12px;
  color: var(--ink-muted);
  border: 1px dashed var(--border-default);
  border-radius: var(--radius-sm);
  background: var(--bg-subtle);
}

/* Task Footprint Bar */
.footprint-strip {
  display: flex;
  align-items: center;
  flex-wrap: wrap;
  gap: 8px 14px;
  padding: 8px 12px;
  border-radius: var(--radius-md);
  border: 1px solid var(--border-subtle);
  background: var(--bg-panel);
  font-size: 11.5px;
}

.fp-item {
  display: inline-flex;
  align-items: center;
  gap: 6px;
}

.fp-lbl {
  color: var(--ink-muted);
  font-size: 11px;
}

.fp-val {
  color: var(--ink-primary);
  font-weight: 500;
}

.fp-val.is-tx {
  color: var(--tx-color);
}

.fp-val.is-rx {
  color: var(--rx-color);
}

.fp-none {
  color: var(--ink-faint);
}

.fp-divider {
  width: 1px;
  height: 14px;
  background: var(--border-subtle);
}

.fp-spacer {
  flex: 1;
}

/* Right Pane & Resize Handle */
.resize-handle {
  width: 4px;
  flex-shrink: 0;
  background: var(--border-subtle);
  cursor: col-resize;
  transition: background-color 0.12s ease;
}

.resize-handle:hover {
  background: var(--accent);
}

.wb-right {
  flex-shrink: 0;
  min-width: 300px;
  max-width: 680px;
  min-height: 0;
}

/* Confirm modal */
.confirm-window {
  max-width: 400px;
}

.confirm-text {
  margin: 0;
  font-size: 13px;
  color: var(--ink-secondary);
  line-height: 1.55;
}

.btn-danger-solid {
  background: var(--danger);
  border-color: var(--danger);
  color: #ffffff;
}

.btn-danger-solid:hover {
  filter: brightness(0.92);
}

/* Responsive fallback for narrow screens */
@media (max-width: 1024px) {
  .wb-rail {
    width: 224px;
  }

  .wb-right {
    position: fixed;
    top: var(--topbar-h);
    right: 0;
    bottom: 0;
    width: min(440px, 92vw) !important;
    z-index: 50;
    border-left: 1px solid var(--border-default);
    box-shadow: -12px 0 32px rgba(0, 0, 0, 0.18);
  }

  .resize-handle {
    display: none;
  }

  .telemetry-pill {
    display: none;
  }
}

@media (max-width: 720px) {
  .wb-body {
    flex-direction: column;
    overflow-y: auto;
  }

  .wb-shell {
    height: auto;
    min-height: 100vh;
    overflow: auto;
  }

  .wb-rail {
    width: 100%;
    border-right: none;
    border-bottom: 1px solid var(--border-subtle);
    max-height: 260px;
  }

  .center-inner {
    padding: 14px 14px 32px;
  }
}
</style>
