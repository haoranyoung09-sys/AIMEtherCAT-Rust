<script setup lang="ts">
import { computed, ref } from 'vue'
import type { PdoSlice } from '../protocol/types'

const props = withDefaults(
  defineProps<{
    label: string
    directionHint: string
    used: number
    limit: number
    slices: PdoSlice[]
    activeTaskId?: string | null
    compact?: boolean
  }>(),
  {
    activeTaskId: null,
    compact: false,
  },
)

const emit = defineEmits<{
  (e: 'selectTask', taskId: string): void
}>()

const hoveredKey = ref<string | null>(null)

const overflow = computed(() => props.used > props.limit)
const totalScale = computed(() => Math.max(props.limit, props.used, 1))
const pct = computed(() => Math.round((props.used / Math.max(props.limit, 1)) * 100))

const ticks = computed(() => {
  const step = props.limit > 80 ? 16 : 16
  const list: number[] = []
  for (let b = 0; b <= props.limit; b += step) {
    list.push(b)
  }
  if (list[list.length - 1] !== props.limit) {
    list.push(props.limit)
  }
  return list
})

function widthPct(len: number): string {
  return `${(len / totalScale.value) * 100}%`
}

function posPct(byteOffset: number): string {
  return `${(byteOffset / totalScale.value) * 100}%`
}
</script>

<template>
  <div class="pdo-block">
    <div class="pdo-head">
      <div class="pdo-title-group">
        <span class="pdo-name">{{ label }}</span>
        <span class="pdo-dir">{{ directionHint }}</span>
      </div>
      <div class="pdo-metrics mono">
        <span :class="{ 'is-overflow': overflow }">
          {{ used }}<span class="pdo-slash">/</span>{{ limit }} B
        </span>
        <span class="pdo-pct">{{ pct }}%</span>
        <span v-if="overflow" class="chip chip-danger">+{{ used - limit }}B 溢出</span>
        <span v-else class="pdo-rem">余 {{ limit - used }}B</span>
      </div>
    </div>

    <div class="pdo-track-wrap">
      <div class="pdo-track" :class="{ 'is-overflow': overflow }">
        <button
          v-for="slice in slices"
          :key="`${slice.appName}-${slice.offset}`"
          type="button"
          class="pdo-seg"
          :class="{
            'is-active': activeTaskId === slice.taskId,
            'is-hovered': hoveredKey === `${slice.appName}-${slice.offset}`,
          }"
          :style="{ width: widthPct(slice.length), backgroundColor: slice.color }"
          :title="`${slice.appName} (${slice.taskName}) · [${slice.offset}..${slice.offset + slice.length}) · ${slice.length} B`"
          @mouseenter="hoveredKey = `${slice.appName}-${slice.offset}`"
          @mouseleave="hoveredKey = null"
          @click="emit('selectTask', slice.taskId)"
        >
          <span v-if="slice.length >= 7" class="seg-txt mono">
            {{ slice.appName }}·{{ slice.length }}B
          </span>
        </button>

        <div
          v-if="!overflow && used < limit"
          class="pdo-free"
          :style="{ width: widthPct(limit - used) }"
        />

        <div
          v-if="overflow"
          class="limit-line"
          :style="{ left: posPct(limit) }"
          :title="`模块硬件上限 ${limit} B`"
        />
      </div>

      <div v-if="!compact" class="pdo-ruler mono">
        <span
          v-for="t in ticks"
          :key="t"
          class="ruler-tick"
          :class="{ 'is-end': t === limit }"
          :style="{ left: posPct(t) }"
        >
          {{ t }}
        </span>
      </div>
    </div>

    <div v-if="!compact && slices.length > 0" class="pdo-legend">
      <button
        v-for="slice in slices"
        :key="`leg-${slice.appName}-${slice.offset}`"
        type="button"
        class="legend-pill mono"
        :class="{
          'is-active': activeTaskId === slice.taskId,
          'is-hovered': hoveredKey === `${slice.appName}-${slice.offset}`,
        }"
        @mouseenter="hoveredKey = `${slice.appName}-${slice.offset}`"
        @mouseleave="hoveredKey = null"
        @click="emit('selectTask', slice.taskId)"
      >
        <i class="legend-swatch" :style="{ backgroundColor: slice.color }" />
        <span class="leg-app">{{ slice.appName }}</span>
        <span class="leg-name">{{ slice.taskName }}</span>
        <span class="leg-range">[{{ slice.offset }}..{{ slice.offset + slice.length }})</span>
      </button>
    </div>
  </div>
</template>

<style scoped>
.pdo-block {
  display: flex;
  flex-direction: column;
  gap: 6px;
}

.pdo-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
  flex-wrap: wrap;
}

.pdo-title-group {
  display: flex;
  align-items: baseline;
  gap: 6px;
}

.pdo-name {
  font-size: 12px;
  font-weight: 600;
  color: var(--ink-primary);
}

.pdo-dir {
  font-size: 11px;
  color: var(--ink-muted);
}

.pdo-metrics {
  display: flex;
  align-items: center;
  gap: 8px;
  font-size: 11.5px;
  color: var(--ink-primary);
}

.pdo-slash {
  color: var(--ink-faint);
  margin: 0 1px;
}

.pdo-metrics .is-overflow {
  color: var(--danger);
  font-weight: 600;
}

.pdo-pct {
  color: var(--ink-muted);
}

.pdo-rem {
  color: var(--ink-muted);
  font-size: 11px;
}

.pdo-track-wrap {
  display: flex;
  flex-direction: column;
  gap: 3px;
}

.pdo-track {
  position: relative;
  display: flex;
  height: 22px;
  border-radius: var(--radius-xs);
  overflow: hidden;
  background: var(--bg-subtle);
  border: 1px solid var(--border-default);
}

.pdo-track.is-overflow {
  border-color: var(--danger);
}

.pdo-seg {
  height: 100%;
  border: none;
  border-right: 1px solid rgba(255, 255, 255, 0.28);
  padding: 0 4px;
  display: flex;
  align-items: center;
  justify-content: center;
  color: #ffffff;
  font-size: 10.5px;
  font-weight: 500;
  overflow: hidden;
  white-space: nowrap;
  cursor: pointer;
  transition: filter 0.12s ease, opacity 0.12s ease;
}

.pdo-seg:hover,
.pdo-seg.is-hovered {
  filter: brightness(1.14);
}

.pdo-seg.is-active {
  box-shadow: inset 0 0 0 1.5px #ffffff;
}

.seg-txt {
  overflow: hidden;
  text-overflow: ellipsis;
}

.pdo-free {
  height: 100%;
  background: repeating-linear-gradient(
    -45deg,
    transparent,
    transparent 5px,
    var(--border-subtle) 5px,
    var(--border-subtle) 6px
  );
}

.limit-line {
  position: absolute;
  top: 0;
  bottom: 0;
  width: 2px;
  background: var(--danger);
  z-index: 2;
}

.pdo-ruler {
  position: relative;
  height: 14px;
  font-size: 10px;
  color: var(--ink-faint);
}

.ruler-tick {
  position: absolute;
  transform: translateX(-50%);
  white-space: nowrap;
}

.ruler-tick:first-child {
  transform: translateX(0);
}

.ruler-tick.is-end {
  transform: translateX(-100%);
}

.pdo-legend {
  display: flex;
  flex-wrap: wrap;
  gap: 5px;
  margin-top: 2px;
}

.legend-pill {
  display: inline-flex;
  align-items: center;
  gap: 5px;
  padding: 2px 6px;
  border-radius: var(--radius-xs);
  border: 1px solid var(--border-subtle);
  background: var(--bg-panel);
  color: var(--ink-secondary);
  font-size: 11px;
  cursor: pointer;
  transition: border-color 0.12s ease, background-color 0.12s ease;
}

.legend-pill:hover,
.legend-pill.is-hovered {
  border-color: var(--border-strong);
  background: var(--bg-hover);
  color: var(--ink-primary);
}

.legend-pill.is-active {
  border-color: var(--accent);
  background: var(--accent-soft);
  color: var(--ink-primary);
}

.legend-swatch {
  width: 7px;
  height: 7px;
  border-radius: 1px;
  flex-shrink: 0;
}

.leg-app {
  font-weight: 600;
  color: var(--ink-primary);
}

.leg-name {
  font-family: var(--font-sans);
}

.leg-range {
  color: var(--ink-muted);
}
</style>
