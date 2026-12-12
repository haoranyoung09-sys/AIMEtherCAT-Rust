<script setup lang="ts">
import { computed, ref } from 'vue'
import {
  DD_BAUDRATE_OPTIONS,
  DD_CONTROL_TYPE_OPTIONS,
  DJI_CONTROL_TYPE_OPTIONS,
  DJI_PACKET_ID_OPTIONS,
  DM_CONTROL_TYPE_OPTIONS,
  LK_CONTROL_TYPE_OPTIONS,
  MODULE_SPECS,
  MS5837_OSR_OPTIONS,
  TASK_CATALOG,
  getDjiMotorReportId,
} from '../protocol/catalog'
import {
  type DjiMotorTask,
  type ModuleTypeCode,
  type TaskInstance,
  TaskTypeId,
} from '../protocol/types'
import HexInput from './HexInput.vue'

const props = defineProps<{
  task: TaskInstance
  slaveSn: string
  appIndex: number
  moduleType: ModuleTypeCode
}>()

const showRos2Schema = ref(false)

const meta = computed(() => TASK_CATALOG[props.task.typeId])
const moduleSpec = computed(() => MODULE_SPECS[props.moduleType])
const forcedCanInst = computed(() => moduleSpec.value.forcedCanInst)

const defaultPubPlaceholder = computed(
  () => `/ecat/sn${props.slaveSn.trim() || '0'}/app${props.appIndex}/read`,
)
const defaultSubPlaceholder = computed(
  () => `/ecat/sn${props.slaveSn.trim() || '0'}/app${props.appIndex}/write`,
)

function autoFillDjiReportIds(task: DjiMotorTask) {
  task.motors.forEach((slot, idx) => {
    slot.can_id = getDjiMotorReportId(task.canPacketId, idx + 1)
  })
}
</script>

<template>
  <div class="tf-root">
    <!-- Hardware / Bus Parameters -->
    <!-- DJI Motor -->
    <section v-if="task.typeId === TaskTypeId.DjiMotor" class="tf-section">
      <div class="tf-section-head">
        <span class="section-label">CAN 总线与电机组</span>
        <div class="tf-head-actions">
          <a
            v-if="meta.docUrl"
            :href="meta.docUrl"
            target="_blank"
            rel="noopener noreferrer"
            class="doc-link"
          >
            {{ meta.docLabel }} ↗
          </a>
        </div>
      </div>

      <div class="tf-grid">
        <div class="tf-field">
          <label class="tf-label">CAN 实例</label>
          <div class="seg-group">
            <button
              type="button"
              class="seg-btn mono"
              :class="{ 'is-active': task.canInst === 1 }"
              :disabled="Boolean(forcedCanInst)"
              @click="task.canInst = 1"
            >
              {{ forcedCanInst === 1 ? 'CAN1 · MCAN6' : 'CAN1' }}
            </button>
            <button
              type="button"
              class="seg-btn mono"
              :class="{ 'is-active': task.canInst === 2 }"
              :disabled="Boolean(forcedCanInst)"
              @click="task.canInst = 2"
            >
              CAN2
            </button>
          </div>
        </div>

        <div class="tf-field">
          <label class="tf-label">控制周期 (ms)</label>
          <input
            v-model.number="task.controlPeriod"
            type="number"
            min="1"
            max="1000"
            class="field-input mono"
          />
        </div>

        <div class="tf-field tf-field-wide">
          <label class="tf-label">控制帧 Packet ID</label>
          <div class="inline-row">
            <select v-model.number="task.canPacketId" class="field-select mono">
              <option v-for="opt in DJI_PACKET_ID_OPTIONS" :key="opt.value" :value="opt.value">
                {{ opt.label }}
              </option>
            </select>
            <button type="button" class="btn" @click="autoFillDjiReportIds(task)">
              填充反馈 ID
            </button>
          </div>
        </div>
      </div>

      <div class="motor-list">
        <div
          v-for="(slot, idx) in task.motors"
          :key="idx"
          class="motor-row-card"
          :class="{ 'is-off': !slot.enabled }"
        >
          <div class="motor-row-top">
            <div class="motor-slot-id">
              <button
                type="button"
                role="switch"
                :aria-checked="slot.enabled"
                class="ui-switch"
                :class="{ 'is-on': slot.enabled }"
                @click="slot.enabled = !slot.enabled"
              />
              <span class="mono slot-name">M{{ idx + 1 }}</span>
              <span v-if="slot.enabled" class="chip chip-rx mono">Tx 9B / Rx 3B</span>
              <span v-else class="slot-off-txt">未启用</span>
            </div>

            <div v-if="slot.enabled" class="motor-inline-controls">
              <div class="compact-field">
                <span class="compact-lbl">反馈 ID</span>
                <HexInput v-model="slot.can_id" :min-digits="3" class="hex-sm" />
              </div>
              <div class="compact-field compact-ctrl">
                <span class="compact-lbl">模式</span>
                <select v-model.number="slot.control_type" class="field-select">
                  <option
                    v-for="opt in DJI_CONTROL_TYPE_OPTIONS"
                    :key="opt.value"
                    :value="opt.value"
                  >
                    {{ opt.label }}
                  </option>
                </select>
              </div>
            </div>
          </div>

          <!-- PID Matrix -->
          <div
            v-if="slot.enabled && (slot.control_type === 2 || slot.control_type === 3)"
            class="pid-table-wrap"
          >
            <table class="pid-table">
              <thead>
                <tr>
                  <th>闭环</th>
                  <th>Kp</th>
                  <th>Ki</th>
                  <th>Kd</th>
                  <th>MaxOut</th>
                  <th>MaxIOut</th>
                </tr>
              </thead>
              <tbody>
                <tr>
                  <td class="pid-loop-cell mono">Speed <span class="pid-bytes">+20B</span></td>
                  <td><input v-model.number="slot.speed_pid.kp" type="number" step="0.5" class="pid-input mono" /></td>
                  <td><input v-model.number="slot.speed_pid.ki" type="number" step="0.1" class="pid-input mono" /></td>
                  <td><input v-model.number="slot.speed_pid.kd" type="number" step="0.1" class="pid-input mono" /></td>
                  <td><input v-model.number="slot.speed_pid.max_out" type="number" step="500" class="pid-input mono" /></td>
                  <td><input v-model.number="slot.speed_pid.max_iout" type="number" step="100" class="pid-input mono" /></td>
                </tr>
                <tr v-if="slot.control_type === 3">
                  <td class="pid-loop-cell mono">Angle <span class="pid-bytes">+20B</span></td>
                  <td><input v-model.number="slot.angle_pid.kp" type="number" step="0.5" class="pid-input mono" /></td>
                  <td><input v-model.number="slot.angle_pid.ki" type="number" step="0.1" class="pid-input mono" /></td>
                  <td><input v-model.number="slot.angle_pid.kd" type="number" step="0.1" class="pid-input mono" /></td>
                  <td><input v-model.number="slot.angle_pid.max_out" type="number" step="500" class="pid-input mono" /></td>
                  <td><input v-model.number="slot.angle_pid.max_iout" type="number" step="100" class="pid-input mono" /></td>
                </tr>
              </tbody>
            </table>
          </div>
        </div>
      </div>
    </section>

    <!-- DM Motor -->
    <section v-else-if="task.typeId === TaskTypeId.DmMotor" class="tf-section">
      <div class="tf-section-head">
        <span class="section-label">CAN 与达妙电机参数</span>
        <a
          v-if="meta.docUrl"
          :href="meta.docUrl"
          target="_blank"
          rel="noopener noreferrer"
          class="doc-link"
        >
          {{ meta.docLabel }} ↗
        </a>
      </div>
      <div class="tf-grid">
        <div class="tf-field">
          <label class="tf-label">CAN 实例</label>
          <div class="seg-group">
            <button
              type="button"
              class="seg-btn mono"
              :class="{ 'is-active': task.canInst === 1 }"
              :disabled="Boolean(forcedCanInst)"
              @click="task.canInst = 1"
            >
              CAN1
            </button>
            <button
              type="button"
              class="seg-btn mono"
              :class="{ 'is-active': task.canInst === 2 }"
              :disabled="Boolean(forcedCanInst)"
              @click="task.canInst = 2"
            >
              CAN2
            </button>
          </div>
        </div>

        <div class="tf-field">
          <label class="tf-label">控制周期 (ms)</label>
          <input v-model.number="task.controlPeriod" type="number" min="1" max="1000" class="field-input mono" />
        </div>

        <div class="tf-field tf-field-wide">
          <label class="tf-label">控制模式</label>
          <select v-model.number="task.controlType" class="field-select">
            <option v-for="opt in DM_CONTROL_TYPE_OPTIONS" :key="opt.value" :value="opt.value">
              {{ opt.label }}
            </option>
          </select>
        </div>

        <div class="tf-field">
          <label class="tf-label">电机 CAN ID (Slave)</label>
          <HexInput v-model="task.canId" :min-digits="2" />
        </div>

        <div class="tf-field">
          <label class="tf-label">主站反馈 ID (Master)</label>
          <HexInput v-model="task.masterId" :min-digits="2" />
        </div>

        <div class="tf-field">
          <label class="tf-label">Pmax (rad)</label>
          <input v-model.number="task.pMax" type="number" step="0.5" min="0.1" class="field-input mono" />
        </div>

        <div class="tf-field">
          <label class="tf-label">Vmax (rad/s)</label>
          <input v-model.number="task.vMax" type="number" step="1" min="0.1" class="field-input mono" />
        </div>

        <div class="tf-field">
          <label class="tf-label">Tmax (N·m)</label>
          <input v-model.number="task.tMax" type="number" step="1" min="0.1" class="field-input mono" />
        </div>
      </div>
    </section>

    <!-- LkTech Motor -->
    <section v-else-if="task.typeId === TaskTypeId.LkMotor" class="tf-section">
      <div class="tf-section-head">
        <span class="section-label">CAN 与瓴控电机参数</span>
        <a
          v-if="meta.docUrl"
          :href="meta.docUrl"
          target="_blank"
          rel="noopener noreferrer"
          class="doc-link"
        >
          {{ meta.docLabel }} ↗
        </a>
      </div>
      <div class="tf-grid">
        <div class="tf-field">
          <label class="tf-label">CAN 实例</label>
          <div class="seg-group">
            <button
              type="button"
              class="seg-btn mono"
              :class="{ 'is-active': task.canInst === 1 }"
              :disabled="Boolean(forcedCanInst)"
              @click="task.canInst = 1"
            >
              CAN1
            </button>
            <button
              type="button"
              class="seg-btn mono"
              :class="{ 'is-active': task.canInst === 2 }"
              :disabled="Boolean(forcedCanInst)"
              @click="task.canInst = 2"
            >
              CAN2
            </button>
          </div>
        </div>

        <div class="tf-field">
          <label class="tf-label">控制周期 (ms)</label>
          <input v-model.number="task.controlPeriod" type="number" min="1" max="1000" class="field-input mono" />
        </div>

        <div class="tf-field tf-field-wide">
          <label class="tf-label">控制模式</label>
          <select v-model.number="task.controlType" class="field-select">
            <option v-for="opt in LK_CONTROL_TYPE_OPTIONS" :key="opt.value" :value="opt.value">
              {{ opt.label }}
            </option>
          </select>
        </div>

        <div v-if="task.controlType !== 8" class="tf-field">
          <label class="tf-label">单机 CAN ID (0x140 + ID)</label>
          <HexInput v-model="task.canPacketId" :min-digits="3" />
        </div>

        <div v-else class="tf-field tf-field-wide">
          <label class="tf-label">广播帧说明</label>
          <div class="inline-note mono">固定使用 0x280 广播控制 1..4 号电机，SDO 省略 can_packet_id</div>
        </div>
      </div>
    </section>

    <!-- DD Motor -->
    <section v-else-if="task.typeId === TaskTypeId.DdMotor" class="tf-section">
      <div class="tf-section-head">
        <span class="section-label">CAN 与本末直驱电机组</span>
      </div>
      <div class="tf-grid">
        <div class="tf-field">
          <label class="tf-label">CAN 实例</label>
          <div class="seg-group">
            <button
              type="button"
              class="seg-btn mono"
              :class="{ 'is-active': task.canInst === 1 }"
              :disabled="Boolean(forcedCanInst)"
              @click="task.canInst = 1"
            >
              CAN1
            </button>
            <button
              type="button"
              class="seg-btn mono"
              :class="{ 'is-active': task.canInst === 2 }"
              :disabled="Boolean(forcedCanInst)"
              @click="task.canInst = 2"
            >
              CAN2
            </button>
          </div>
        </div>

        <div class="tf-field">
          <label class="tf-label">CAN 波特率</label>
          <select v-model.number="task.canBaudrate" class="field-select">
            <option v-for="opt in DD_BAUDRATE_OPTIONS" :key="opt.value" :value="opt.value">
              {{ opt.label }}
            </option>
          </select>
        </div>

        <div class="tf-field">
          <label class="tf-label">控制周期 (ms)</label>
          <input v-model.number="task.controlPeriod" type="number" min="1" max="1000" class="field-input mono" />
        </div>

        <div class="tf-field">
          <label class="tf-label">控制帧 Packet ID</label>
          <HexInput v-model="task.canPacketId" :min-digits="2" />
        </div>
      </div>

      <div class="motor-list">
        <div
          v-for="(slot, idx) in task.motors"
          :key="idx"
          class="motor-row-card"
          :class="{ 'is-off': !slot.enabled }"
        >
          <div class="motor-row-top">
            <div class="motor-slot-id">
              <button
                type="button"
                role="switch"
                :aria-checked="slot.enabled"
                class="ui-switch"
                :class="{ 'is-on': slot.enabled }"
                @click="slot.enabled = !slot.enabled"
              />
              <span class="mono slot-name">DD{{ idx + 1 }}</span>
              <span v-if="!slot.enabled" class="slot-off-txt">未启用</span>
            </div>

            <div v-if="slot.enabled" class="motor-inline-controls">
              <div class="compact-field">
                <span class="compact-lbl">反馈 ID</span>
                <HexInput v-model="slot.can_id" :min-digits="2" class="hex-sm" />
              </div>
              <div class="compact-field compact-ctrl">
                <span class="compact-lbl">模式</span>
                <select v-model.number="slot.control_type" class="field-select">
                  <option v-for="opt in DD_CONTROL_TYPE_OPTIONS" :key="opt.value" :value="opt.value">
                    {{ opt.label }}
                  </option>
                </select>
              </div>
            </div>
          </div>
        </div>
      </div>
    </section>

    <!-- HIPNUC IMU -->
    <section v-else-if="task.typeId === TaskTypeId.HipnucImuCan" class="tf-section">
      <div class="tf-section-head">
        <span class="section-label">CAN 与超核 HI92 IMU</span>
      </div>
      <div class="tf-grid">
        <div class="tf-field">
          <label class="tf-label">CAN 实例</label>
          <div class="seg-group">
            <button
              type="button"
              class="seg-btn mono"
              :class="{ 'is-active': task.canInst === 1 }"
              :disabled="Boolean(forcedCanInst)"
              @click="task.canInst = 1"
            >
              CAN1
            </button>
            <button
              type="button"
              class="seg-btn mono"
              :class="{ 'is-active': task.canInst === 2 }"
              :disabled="Boolean(forcedCanInst)"
              @click="task.canInst = 2"
            >
              CAN2
            </button>
          </div>
        </div>

        <div class="tf-field">
          <label class="tf-label">ROS 2 Frame</label>
          <input v-model="task.frameName" type="text" placeholder="imu_link" class="field-input mono" />
        </div>

        <div class="tf-field">
          <label class="tf-label">Packet 1 ID (四元数)</label>
          <HexInput v-model="task.packet1Id" :min-digits="3" />
        </div>

        <div class="tf-field">
          <label class="tf-label">Packet 2 ID (加速度)</label>
          <HexInput v-model="task.packet2Id" :min-digits="3" />
        </div>

        <div class="tf-field">
          <label class="tf-label">Packet 3 ID (角速度)</label>
          <HexInput v-model="task.packet3Id" :min-digits="3" />
        </div>
      </div>
    </section>

    <!-- SuperCap -->
    <section v-else-if="task.typeId === TaskTypeId.SuperCap" class="tf-section">
      <div class="tf-section-head">
        <span class="section-label">CAN 与超级电容通信</span>
      </div>
      <div class="tf-grid">
        <div class="tf-field">
          <label class="tf-label">CAN 实例</label>
          <div class="seg-group">
            <button
              type="button"
              class="seg-btn mono"
              :class="{ 'is-active': task.canInst === 1 }"
              :disabled="Boolean(forcedCanInst)"
              @click="task.canInst = 1"
            >
              CAN1
            </button>
            <button
              type="button"
              class="seg-btn mono"
              :class="{ 'is-active': task.canInst === 2 }"
              :disabled="Boolean(forcedCanInst)"
              @click="task.canInst = 2"
            >
              CAN2
            </button>
          </div>
        </div>

        <div class="tf-field">
          <label class="tf-label">Chassis → Cap ID</label>
          <HexInput v-model="task.chassisToCapId" :min-digits="3" />
        </div>

        <div class="tf-field">
          <label class="tf-label">Cap → Chassis ID</label>
          <HexInput v-model="task.capToChassisId" :min-digits="3" />
        </div>
      </div>
    </section>

    <!-- MS5837 -->
    <section v-else-if="task.typeId === TaskTypeId.Ms5837" class="tf-section">
      <div class="tf-section-head">
        <span class="section-label">I2C 与 MS5837-30BA</span>
      </div>
      <div class="tf-grid">
        <div class="tf-field">
          <label class="tf-label">I2C 总线</label>
          <div class="seg-group">
            <button type="button" class="seg-btn mono is-active" @click="task.i2cId = 3">I2C3</button>
          </div>
        </div>
        <div class="tf-field">
          <label class="tf-label">过采样率 (OSR)</label>
          <select v-model.number="task.osrId" class="field-select mono">
            <option v-for="opt in MS5837_OSR_OPTIONS" :key="opt.value" :value="opt.value">
              {{ opt.label }}
            </option>
          </select>
        </div>
      </div>
    </section>

    <!-- DSHOT -->
    <section v-else-if="task.typeId === TaskTypeId.Dshot" class="tf-section">
      <div class="tf-section-head">
        <span class="section-label">TIM 与 DSHOT600</span>
      </div>
      <div class="tf-grid">
        <div class="tf-field">
          <label class="tf-label">TIM 端口</label>
          <div class="seg-group">
            <button type="button" class="seg-btn mono" :class="{ 'is-active': task.dshotId === 1 }" @click="task.dshotId = 1">
              Port 1
            </button>
            <button type="button" class="seg-btn mono" :class="{ 'is-active': task.dshotId === 2 }" @click="task.dshotId = 2">
              Port 2
            </button>
          </div>
        </div>
        <div class="tf-field">
          <label class="tf-label">安全初始油门 (0..2047)</label>
          <input v-model.number="task.initValue" type="number" min="0" max="2047" class="field-input mono" />
        </div>
      </div>
    </section>

    <!-- OnBoard PWM -->
    <section v-else-if="task.typeId === TaskTypeId.OnBoardPwm" class="tf-section">
      <div class="tf-section-head">
        <span class="section-label">TIM 板载 PWM</span>
      </div>
      <div class="tf-grid">
        <div class="tf-field">
          <label class="tf-label">TIM 端口</label>
          <div class="seg-group">
            <button type="button" class="seg-btn mono" :class="{ 'is-active': task.portId === 1 }" @click="task.portId = 1">
              Port 1
            </button>
            <button type="button" class="seg-btn mono" :class="{ 'is-active': task.portId === 2 }" @click="task.portId = 2">
              Port 2
            </button>
          </div>
        </div>
        <div class="tf-field">
          <label class="tf-label">PWM 周期 (µs)</label>
          <input v-model.number="task.pwmPeriod" type="number" min="100" max="65535" step="1000" class="field-input mono" />
        </div>
        <div class="tf-field">
          <label class="tf-label">初始脉宽 (µs)</label>
          <input v-model.number="task.initValue" type="number" min="0" max="65535" step="50" class="field-input mono" />
        </div>
      </div>
    </section>

    <!-- External PWM -->
    <section v-else-if="task.typeId === TaskTypeId.ExternalPwm" class="tf-section">
      <div class="tf-section-head">
        <span class="section-label">UART 外置 16 路 PWM</span>
      </div>
      <div class="tf-grid">
        <div class="tf-field">
          <label class="tf-label">UART 接口</label>
          <div class="seg-group">
            <button type="button" class="seg-btn mono" :class="{ 'is-active': task.uartId === 1 }" @click="task.uartId = 1">
              UART1
            </button>
            <button type="button" class="seg-btn mono" :class="{ 'is-active': task.uartId === 4 }" @click="task.uartId = 4">
              UART4
            </button>
          </div>
        </div>
        <div class="tf-field">
          <label class="tf-label">启用通道数 (1..16)</label>
          <input v-model.number="task.channelNum" type="number" min="1" max="16" class="field-input mono" />
        </div>
        <div class="tf-field">
          <label class="tf-label">PWM 周期 (µs)</label>
          <input v-model.number="task.pwmPeriod" type="number" min="100" max="65535" step="1000" class="field-input mono" />
        </div>
        <div class="tf-field">
          <label class="tf-label">初始脉宽 (µs)</label>
          <input v-model.number="task.initValue" type="number" min="0" max="65535" step="50" class="field-input mono" />
        </div>
      </div>
    </section>

    <!-- Connection Lost Protection -->
    <section class="tf-section">
      <div class="tf-section-head">
        <span class="section-label">断线保护策略</span>
      </div>
      <div class="tf-grid">
        <div v-if="meta.hasRead" class="tf-field">
          <label class="tf-label">遥测断线 (Read Lost)</label>
          <div class="seg-group">
            <button
              type="button"
              class="seg-btn"
              :class="{ 'is-active': task.connectionLostReadAction === 0x01 }"
              @click="task.connectionLostReadAction = 0x01"
            >
              保持末值 <span class="mono seg-code">0x01</span>
            </button>
            <button
              type="button"
              class="seg-btn"
              :class="{ 'is-active': task.connectionLostReadAction === 0x02 }"
              @click="task.connectionLostReadAction = 0x02"
            >
              安全归零 <span class="mono seg-code">0x02</span>
            </button>
          </div>
        </div>

        <div v-if="meta.hasWrite" class="tf-field">
          <label class="tf-label">控制断线 (Write Lost)</label>
          <div class="seg-group">
            <button
              type="button"
              class="seg-btn"
              :class="{ 'is-active': task.connectionLostWriteAction === 0x01 }"
              @click="task.connectionLostWriteAction = 0x01"
            >
              保持末值 <span class="mono seg-code">0x01</span>
            </button>
            <button
              type="button"
              class="seg-btn"
              :class="{ 'is-active': task.connectionLostWriteAction === 0x02 }"
              @click="task.connectionLostWriteAction = 0x02"
            >
              安全归零 <span class="mono seg-code">0x02</span>
            </button>
          </div>
        </div>
      </div>
    </section>

    <!-- ROS 2 Topics -->
    <section class="tf-section">
      <div class="tf-section-head">
        <span class="section-label">ROS 2 话题映射</span>
        <button
          type="button"
          class="btn btn-ghost btn-xs"
          @click="showRos2Schema = !showRos2Schema"
        >
          {{ showRos2Schema ? '隐藏消息结构' : '查看消息结构' }}
        </button>
      </div>

      <div class="tf-grid">
        <div v-if="meta.hasRead" class="tf-field">
          <label class="tf-label">发布话题 <span class="mono lbl-sub">pub_topic · Tx</span></label>
          <input
            v-model="task.pubTopic"
            type="text"
            :placeholder="defaultPubPlaceholder"
            spellcheck="false"
            class="field-input mono"
          />
        </div>

        <div v-if="meta.hasWrite" class="tf-field">
          <label class="tf-label">订阅话题 <span class="mono lbl-sub">sub_topic · Rx</span></label>
          <input
            v-model="task.subTopic"
            type="text"
            :placeholder="defaultSubPlaceholder"
            spellcheck="false"
            class="field-input mono"
          />
        </div>
      </div>

      <div v-if="showRos2Schema" class="schema-stack">
        <div v-for="msg in meta.ros2Messages" :key="msg.msgType" class="schema-block">
          <div class="schema-head">
            <span class="chip" :class="msg.direction.startsWith('Read') ? 'chip-tx' : 'chip-rx'">
              {{ msg.direction }}
            </span>
            <code class="mono schema-type">{{ msg.msgType }}</code>
          </div>
          <table class="schema-table">
            <thead>
              <tr>
                <th>Type</th>
                <th>Field</th>
                <th>说明</th>
              </tr>
            </thead>
            <tbody>
              <tr v-for="f in msg.fields" :key="f.name">
                <td class="mono cell-type">{{ f.type }}</td>
                <td class="mono cell-name">{{ f.name }}</td>
                <td class="cell-desc">{{ f.desc }}</td>
              </tr>
            </tbody>
          </table>
        </div>
      </div>
    </section>
  </div>
</template>

<style scoped>
.tf-root {
  display: flex;
  flex-direction: column;
  gap: 20px;
}

.tf-section {
  display: flex;
  flex-direction: column;
  gap: 10px;
}

.tf-section + .tf-section {
  padding-top: 16px;
  border-top: 1px solid var(--border-subtle);
}

.tf-section-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
}

.doc-link {
  font-size: 11.5px;
  color: var(--accent);
  text-decoration: none;
  font-weight: 500;
}

.doc-link:hover {
  text-decoration: underline;
}

.tf-grid {
  display: grid;
  grid-template-columns: repeat(auto-fill, minmax(210px, 1fr));
  gap: 12px 16px;
}

.tf-field {
  display: flex;
  flex-direction: column;
  gap: 5px;
}

.tf-field-wide {
  grid-column: span 2;
}

@media (max-width: 700px) {
  .tf-field-wide {
    grid-column: span 1;
  }
}

.tf-label {
  font-size: 12px;
  font-weight: 500;
  color: var(--ink-secondary);
  display: flex;
  align-items: center;
  gap: 6px;
}

.lbl-sub {
  font-size: 11px;
  color: var(--ink-muted);
  font-weight: 400;
}

.inline-row {
  display: flex;
  gap: 6px;
}

.inline-row .field-select {
  flex: 1;
  min-width: 0;
}

.inline-note {
  padding: 6px 10px;
  border-radius: var(--radius-sm);
  border: 1px solid var(--border-subtle);
  background: var(--bg-subtle);
  color: var(--ink-secondary);
  font-size: 11.5px;
}

.seg-code {
  font-size: 10.5px;
  opacity: 0.65;
}

/* Motor slot cards */
.motor-list {
  display: flex;
  flex-direction: column;
  gap: 8px;
  margin-top: 4px;
}

.motor-row-card {
  border: 1px solid var(--border-default);
  border-radius: var(--radius-sm);
  background: var(--bg-panel);
  padding: 10px 12px;
  display: flex;
  flex-direction: column;
  gap: 10px;
}

.motor-row-card.is-off {
  background: var(--bg-subtle);
  border-color: var(--border-subtle);
}

.motor-row-top {
  display: flex;
  align-items: center;
  justify-content: space-between;
  flex-wrap: wrap;
  gap: 10px;
}

.motor-slot-id {
  display: flex;
  align-items: center;
  gap: 8px;
}

.slot-name {
  font-size: 12.5px;
  font-weight: 600;
  color: var(--ink-primary);
  min-width: 24px;
}

.slot-off-txt {
  font-size: 11.5px;
  color: var(--ink-faint);
}

.motor-inline-controls {
  display: flex;
  align-items: center;
  flex-wrap: wrap;
  gap: 10px;
  flex: 1;
  justify-content: flex-end;
}

.compact-field {
  display: flex;
  align-items: center;
  gap: 6px;
}

.compact-lbl {
  font-size: 11.5px;
  color: var(--ink-muted);
  white-space: nowrap;
}

.hex-sm {
  width: 92px;
  flex-shrink: 0;
}

.compact-ctrl {
  min-width: 220px;
  flex: 0 1 280px;
}

/* Tabular PID matrix */
.pid-table-wrap {
  border-top: 1px solid var(--border-subtle);
  padding-top: 8px;
  overflow-x: auto;
}

.pid-table {
  width: 100%;
  border-collapse: collapse;
  font-size: 11.5px;
}

.pid-table th {
  text-align: left;
  font-weight: 500;
  color: var(--ink-muted);
  padding: 0 4px 5px;
  font-size: 11px;
}

.pid-table td {
  padding: 3px 4px;
}

.pid-loop-cell {
  white-space: nowrap;
  font-weight: 600;
  color: var(--ink-secondary);
  width: 96px;
}

.pid-bytes {
  font-weight: 400;
  font-size: 10px;
  color: var(--ink-faint);
}

.pid-input {
  width: 100%;
  min-width: 68px;
  height: 26px;
  padding: 0 7px;
  border: 1px solid var(--border-subtle);
  border-radius: var(--radius-xs);
  background: var(--bg-subtle);
  color: var(--ink-primary);
  font-size: 11.5px;
  outline: none;
}

.pid-input:focus {
  border-color: var(--accent);
  background: var(--bg-panel);
}

/* ROS 2 Schema */
.schema-stack {
  display: flex;
  flex-direction: column;
  gap: 10px;
  margin-top: 4px;
}

.schema-block {
  border: 1px solid var(--border-subtle);
  border-radius: var(--radius-sm);
  overflow: hidden;
  background: var(--bg-subtle);
}

.schema-head {
  display: flex;
  align-items: center;
  gap: 8px;
  padding: 7px 10px;
  border-bottom: 1px solid var(--border-subtle);
  background: var(--bg-panel);
}

.schema-type {
  font-size: 11.5px;
  color: var(--ink-primary);
}

.schema-table {
  width: 100%;
  border-collapse: collapse;
  font-size: 11.5px;
}

.schema-table th {
  text-align: left;
  padding: 5px 10px;
  font-weight: 600;
  color: var(--ink-muted);
  border-bottom: 1px solid var(--border-subtle);
  font-size: 11px;
}

.schema-table td {
  padding: 5px 10px;
  border-bottom: 1px solid var(--border-subtle);
}

.schema-table tr:last-child td {
  border-bottom: none;
}

.cell-type {
  color: var(--hl-tag);
  white-space: nowrap;
}

.cell-name {
  color: var(--ink-primary);
  white-space: nowrap;
}

.cell-desc {
  color: var(--ink-secondary);
}
</style>
