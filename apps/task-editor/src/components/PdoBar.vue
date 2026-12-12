<script setup lang="ts">
import { computed } from 'vue'
import type { PdoSlice } from '../protocol/types'

const props = defineProps<{
  label: string
  directionHint: string
  used: number
  limit: number
  slices: PdoSlice[]
}>()

const overflow = computed(() => props.used > props.limit)
const totalScale = computed(() => Math.max(props.limit, props.used, 1))
const pct = computed(() => Math.round((props.used / Math.max(props.limit, 1)) * 100))

function widthPct(len: number): string {
  return `${(len / totalScale.value) * 100}%`
}
</script>

<template>
  <div class="pdo-bar-wrap">
    <div class="pdo-header">
      <div class="pdo-title">
        <strong>{{ label }}</strong>
        <span class="pdo-hint">{{ directionHint }}</span>
      </div>
      <div class="pdo-stats mono">
        <span :class="{ 'is-overflow': overflow }">{{ used }} / {{ limit }} B</span>
        <span class="pdo-pct">({{ pct }}%)</span>
        <el-tag v-if="overflow" type="danger" size="small" effect="dark">溢出 +{{ used - limit }}B</el-tag>
        <el-tag v-else type="success" size="small" effect="plain">剩余 {{ limit - used }}B</el-tag>
      </div>
    </div>

    <div class="pdo-track" :class="{ 'track-overflow': overflow }">
      <el-tooltip
        v-for="slice in slices"
        :key="`${slice.appName}-${slice.offset}`"
        placement="top"
        :content="`${slice.appName} (${slice.taskName}) · 偏移 [${slice.offset}..${slice.offset + slice.length}) · ${slice.length} B`"
      >
        <div
          class="pdo-segment"
          :style="{ width: widthPct(slice.length), backgroundColor: slice.color }"
        >
          <span v-if="slice.length >= 6" class="seg-label">
            {{ slice.appName }} ({{ slice.length }}B)
          </span>
        </div>
      </el-tooltip>

      <div
        v-if="!overflow && used < limit"
        class="pdo-free"
        :style="{ width: widthPct(limit - used) }"
      />

      <div
        v-if="overflow"
        class="limit-marker"
        :style="{ left: `${(limit / totalScale) * 100}%` }"
        :title="`模块上限: ${limit} B`"
      />
    </div>

    <div v-if="slices.length > 0" class="pdo-legend">
      <span
        v-for="slice in slices"
        :key="`leg-${slice.appName}-${slice.offset}`"
        class="legend-item mono"
      >
        <i class="legend-dot" :style="{ backgroundColor: slice.color }" />
        {{ slice.appName }} {{ slice.taskName }} [{{ slice.offset }}..{{ slice.offset + slice.length }})
      </span>
    </div>
  </div>
</template>

<style scoped>
.pdo-bar-wrap {
  display: flex;
  flex-direction: column;
  gap: 6px;
}

.pdo-header {
  display: flex;
  justify-content: space-between;
  align-items: center;
  flex-wrap: wrap;
  gap: 8px;
  font-size: 13px;
}

.pdo-title {
  display: flex;
  align-items: center;
  gap: 6px;
}

.pdo-hint {
  color: var(--text-muted);
  font-size: 12px;
}

.pdo-stats {
  display: flex;
  align-items: center;
  gap: 8px;
  font-size: 12.5px;
}

.pdo-stats .is-overflow {
  color: #dc2626;
  font-weight: 700;
}

.pdo-pct {
  color: var(--text-muted);
}

.pdo-track {
  position: relative;
  display: flex;
  height: 24px;
  border-radius: 6px;
  overflow: hidden;
  background: #e2e8f0;
  border: 1px solid #cbd5e1;
}

.pdo-track.track-overflow {
  border-color: #ef4444;
  box-shadow: 0 0 0 2px rgba(239, 68, 68, 0.15);
}

.pdo-segment {
  height: 100%;
  display: flex;
  align-items: center;
  justify-content: center;
  color: #ffffff;
  font-size: 11px;
  font-weight: 600;
  border-right: 1px solid rgba(255, 255, 255, 0.45);
  overflow: hidden;
  white-space: nowrap;
  padding: 0 4px;
  cursor: default;
  transition: filter 0.15s ease;
}

.pdo-segment:hover {
  filter: brightness(1.08);
}

.seg-label {
  text-overflow: ellipsis;
  overflow: hidden;
}

.pdo-free {
  height: 100%;
  background: repeating-linear-gradient(
    -45deg,
    #f1f5f9,
    #f1f5f9 6px,
    #e2e8f0 6px,
    #e2e8f0 12px
  );
}

.limit-marker {
  position: absolute;
  top: 0;
  bottom: 0;
  width: 2px;
  background: #dc2626;
  z-index: 2;
}

.pdo-legend {
  display: flex;
  flex-wrap: wrap;
  gap: 6px 12px;
  font-size: 11.5px;
  color: var(--text-secondary);
}

.legend-item {
  display: inline-flex;
  align-items: center;
  gap: 5px;
}

.legend-dot {
  width: 8px;
  height: 8px;
  border-radius: 50%;
  display: inline-block;
}
</style>
