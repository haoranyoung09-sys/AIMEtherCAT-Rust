<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted } from 'vue'
import {
  ACTUATOR_TASK_IDS,
  MODULE_SPECS,
  SENSOR_TASK_IDS,
  TASK_CATALOG,
  createDefaultTask,
} from '../protocol/catalog'
import { getTaskPdoSizes } from '../protocol/compiler'
import type { ModuleTypeCode, TaskTypeId } from '../protocol/types'

const props = defineProps<{
  open: boolean
  moduleType: ModuleTypeCode
  slaveSn: string
}>()

const emit = defineEmits<{
  (e: 'close'): void
  (e: 'pick', taskType: TaskTypeId): void
}>()

const spec = computed(() => MODULE_SPECS[props.moduleType])

function isAllowed(tid: TaskTypeId): boolean {
  return !spec.value.allowedTaskTypes || spec.value.allowedTaskTypes.includes(tid)
}

function defaultSizeHint(tid: TaskTypeId): string {
  const sample = createDefaultTask(tid, '0', 1)
  const { readLen, writeLen } = getTaskPdoSizes(sample)
  if (readLen > 0 && writeLen > 0) return `Tx ${readLen}B · Rx ${writeLen}B`
  if (readLen > 0) return `Tx ${readLen}B`
  return `Rx ${writeLen}B`
}

function hexId(tid: TaskTypeId): string {
  return `0x${tid.toString(16).toUpperCase().padStart(2, '0')}`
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
      <div class="modal-window picker-window">
        <div class="modal-header">
          <div class="picker-head">
            <h3 class="modal-title">添加任务到 sn{{ slaveSn || '0' }}</h3>
            <span class="chip mono">{{ spec.shortName }}</span>
          </div>
          <button type="button" class="btn btn-ghost btn-icon" aria-label="关闭" @click="emit('close')">
            <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2">
              <path d="M18 6L6 18M6 6l12 12" />
            </svg>
          </button>
        </div>

        <div class="modal-body picker-body">
          <div v-if="spec.firmwareNote" class="fw-note">
            {{ spec.firmwareNote }}
          </div>

          <section class="picker-section">
            <div class="section-label">执行器与电机 (Actuators)</div>
            <div class="picker-grid">
              <button
                v-for="tid in ACTUATOR_TASK_IDS"
                :key="tid"
                type="button"
                class="picker-card"
                :disabled="!isAllowed(tid)"
                @click="emit('pick', tid)"
              >
                <div class="card-top">
                  <span class="card-bar" :style="{ backgroundColor: TASK_CATALOG[tid].color }" />
                  <span class="card-name">{{ TASK_CATALOG[tid].name }}</span>
                  <span class="card-code mono">{{ hexId(tid) }}</span>
                </div>
                <div class="card-meta mono">
                  <span>{{ TASK_CATALOG[tid].busLabel }}</span>
                  <span>{{ defaultSizeHint(tid) }}</span>
                </div>
              </button>
            </div>
          </section>

          <section class="picker-section">
            <div class="section-label">传感器与遥控器 (RCs & Sensors)</div>
            <div class="picker-grid">
              <button
                v-for="tid in SENSOR_TASK_IDS"
                :key="tid"
                type="button"
                class="picker-card"
                :disabled="!isAllowed(tid)"
                @click="emit('pick', tid)"
              >
                <div class="card-top">
                  <span class="card-bar" :style="{ backgroundColor: TASK_CATALOG[tid].color }" />
                  <span class="card-name">{{ TASK_CATALOG[tid].name }}</span>
                  <span class="card-code mono">{{ hexId(tid) }}</span>
                </div>
                <div class="card-meta mono">
                  <span>{{ TASK_CATALOG[tid].busLabel }}</span>
                  <span>{{ defaultSizeHint(tid) }}</span>
                </div>
              </button>
            </div>
          </section>
        </div>
      </div>
    </div>
  </Teleport>
</template>

<style scoped>
.picker-window {
  max-width: 720px;
}

.picker-head {
  display: flex;
  align-items: center;
  gap: 8px;
}

.picker-body {
  display: flex;
  flex-direction: column;
  gap: 16px;
}

.fw-note {
  padding: 8px 10px;
  border-radius: var(--radius-sm);
  border: 1px solid var(--warn-border);
  background: var(--warn-soft);
  color: var(--warn);
  font-size: 12px;
}

.picker-section {
  display: flex;
  flex-direction: column;
  gap: 8px;
}

.picker-grid {
  display: grid;
  grid-template-columns: repeat(auto-fill, minmax(200px, 1fr));
  gap: 8px;
}

.picker-card {
  display: flex;
  flex-direction: column;
  gap: 6px;
  padding: 10px 11px;
  border: 1px solid var(--border-subtle);
  border-radius: var(--radius-sm);
  background: var(--bg-panel);
  text-align: left;
  cursor: pointer;
  transition: border-color 0.12s ease, background-color 0.12s ease;
}

.picker-card:hover:not(:disabled) {
  border-color: var(--accent);
  background: var(--bg-hover);
}

.picker-card:disabled {
  opacity: 0.36;
  cursor: not-allowed;
  background: var(--bg-subtle);
}

.card-top {
  display: flex;
  align-items: center;
  gap: 7px;
}

.card-bar {
  width: 3px;
  height: 13px;
  border-radius: 1px;
  flex-shrink: 0;
}

.card-name {
  font-size: 12.5px;
  font-weight: 600;
  color: var(--ink-primary);
  flex: 1;
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.card-code {
  font-size: 11px;
  color: var(--ink-muted);
}

.card-meta {
  display: flex;
  align-items: center;
  justify-content: space-between;
  font-size: 11px;
  color: var(--ink-muted);
  padding-left: 10px;
}
</style>
