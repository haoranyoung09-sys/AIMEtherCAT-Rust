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

function toggleAllDjiMotors(task: DjiMotorTask, enabled: boolean) {
  task.motors.forEach((slot) => {
    slot.enabled = enabled
  })
}
</script>

<template>
  <div class="tf-root">
    <!-- 1. Task / Connection Lost Configuration -->
    <div class="el-divider is-left tf-divider">
      <span class="el-divider-label">任务与断线保护 (Task Configuration)</span>
    </div>

    <div class="tf-rows">
      <!-- Control Period (Motor tasks) -->
      <div
        v-if="
          task.typeId === TaskTypeId.DjiMotor ||
          task.typeId === TaskTypeId.DmMotor ||
          task.typeId === TaskTypeId.LkMotor ||
          task.typeId === TaskTypeId.DdMotor
        "
        class="tf-row"
      >
        <label class="tf-row-lbl">控制周期 (Control Period)</label>
        <div class="tf-row-ctrl tf-narrow">
          <div class="input-group">
            <input
              v-model.number="task.controlPeriod"
              type="number"
              min="1"
              max="1000"
              class="field-input mono"
            />
            <span class="input-suffix mono">ms</span>
          </div>
        </div>
      </div>

      <div v-if="meta.hasWrite" class="tf-row">
        <label class="tf-row-lbl">控制断线策略 (Control Lost)</label>
        <div class="tf-row-ctrl">
          <div class="radio-group">
            <span
              class="radio-opt"
              :class="{ 'is-active': task.connectionLostWriteAction === 0x01 }"
              @click="task.connectionLostWriteAction = 0x01"
            >
              <span class="radio-dot" />
              <span>Keep Last <span class="mono lbl-code">0x01</span></span>
            </span>
            <span
              class="radio-opt"
              :class="{ 'is-active': task.connectionLostWriteAction === 0x02 }"
              @click="task.connectionLostWriteAction = 0x02"
            >
              <span class="radio-dot" />
              <span>Reset to Default <span class="mono lbl-code">0x02</span></span>
            </span>
          </div>
        </div>
      </div>

      <div v-if="meta.hasRead" class="tf-row">
        <label class="tf-row-lbl">遥测断线策略 (Report Lost)</label>
        <div class="tf-row-ctrl">
          <div class="radio-group">
            <span
              class="radio-opt"
              :class="{ 'is-active': task.connectionLostReadAction === 0x01 }"
              @click="task.connectionLostReadAction = 0x01"
            >
              <span class="radio-dot" />
              <span>Keep Last <span class="mono lbl-code">0x01</span></span>
            </span>
            <span
              class="radio-opt"
              :class="{ 'is-active': task.connectionLostReadAction === 0x02 }"
              @click="task.connectionLostReadAction = 0x02"
            >
              <span class="radio-dot" />
              <span>Reset to Default <span class="mono lbl-code">0x02</span></span>
            </span>
          </div>
        </div>
      </div>
    </div>

    <!-- 2. Bus & Hardware Configuration -->
    <!-- DJI Motor -->
    <template v-if="task.typeId === TaskTypeId.DjiMotor">
      <div class="el-divider is-left tf-divider">
        <span class="el-divider-label">
          CAN 与电机配置 (DJI Motor)
          <a
            v-if="meta.docUrl"
            :href="meta.docUrl"
            target="_blank"
            rel="noopener noreferrer"
            class="doc-link"
          >
            {{ meta.docLabel }} ↗
          </a>
        </span>
      </div>

      <div class="tf-rows">
        <div class="tf-row">
          <label class="tf-row-lbl">CAN 接口 (CAN Port)</label>
          <div class="tf-row-ctrl">
            <div class="radio-group">
              <span
                class="radio-opt"
                :class="{ 'is-active': task.canInst === 1, 'is-disabled': Boolean(forcedCanInst) }"
                @click="!forcedCanInst && (task.canInst = 1)"
              >
                <span class="radio-dot" />
                <span class="mono">{{ forcedCanInst === 1 ? 'CAN1 (MCAN6)' : 'CAN1' }}</span>
              </span>
              <span
                class="radio-opt"
                :class="{ 'is-active': task.canInst === 2, 'is-disabled': Boolean(forcedCanInst) }"
                @click="!forcedCanInst && (task.canInst = 2)"
              >
                <span class="radio-dot" />
                <span class="mono">CAN2</span>
              </span>
            </div>
            <span class="chip mono">1 Mbit/s</span>
          </div>
        </div>

        <div class="tf-row">
          <label class="tf-row-lbl">控制帧 ID (Packet ID)</label>
          <div class="tf-row-ctrl tf-inline-wrap">
            <select v-model.number="task.canPacketId" class="field-select mono tf-select-wide">
              <option v-for="opt in DJI_PACKET_ID_OPTIONS" :key="opt.value" :value="opt.value">
                {{ opt.label }}
              </option>
            </select>
            <button type="button" class="btn btn-sm" @click="autoFillDjiReportIds(task)">
              自动填充反馈 ID
            </button>
            <button type="button" class="btn btn-ghost btn-xs" @click="toggleAllDjiMotors(task, true)">
              全开
            </button>
            <button type="button" class="btn btn-ghost btn-xs" @click="toggleAllDjiMotors(task, false)">
              全关
            </button>
          </div>
        </div>
      </div>

      <div class="motor-list">
        <div
          v-for="(slot, idx) in task.motors"
          :key="idx"
          class="motor-card"
          :class="{ 'is-off': !slot.enabled }"
        >
          <div class="motor-card-row">
            <div class="motor-slot-head">
              <button
                type="button"
                role="switch"
                :aria-checked="slot.enabled"
                class="ui-switch"
                :class="{ 'is-on': slot.enabled }"
                @click="slot.enabled = !slot.enabled"
              />
              <span class="mono slot-name">Motor {{ idx + 1 }}</span>
              <span v-if="slot.enabled" class="chip chip-tx mono">Tx 9B · Rx 3B</span>
              <span v-else class="slot-off-txt">未启用</span>
            </div>

            <div v-if="slot.enabled" class="motor-inline-ctrls">
              <div class="mini-field">
                <span class="mini-lbl">反馈 ID</span>
                <HexInput v-model="slot.can_id" :min-digits="3" class="hex-sm" />
              </div>
              <div class="mini-field mini-ctrl-type">
                <span class="mini-lbl">控制模式</span>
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

          <div
            v-if="slot.enabled && (slot.control_type === 2 || slot.control_type === 3)"
            class="pid-box"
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
                  <td class="pid-loop mono">Speed <span class="pid-bytes">+20B</span></td>
                  <td><input v-model.number="slot.speed_pid.kp" type="number" step="0.5" class="pid-input mono" /></td>
                  <td><input v-model.number="slot.speed_pid.ki" type="number" step="0.1" class="pid-input mono" /></td>
                  <td><input v-model.number="slot.speed_pid.kd" type="number" step="0.1" class="pid-input mono" /></td>
                  <td><input v-model.number="slot.speed_pid.max_out" type="number" step="500" class="pid-input mono" /></td>
                  <td><input v-model.number="slot.speed_pid.max_iout" type="number" step="100" class="pid-input mono" /></td>
                </tr>
                <tr v-if="slot.control_type === 3">
                  <td class="pid-loop mono">Angle <span class="pid-bytes">+20B</span></td>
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
    </template>

    <!-- DM Motor -->
    <template v-else-if="task.typeId === TaskTypeId.DmMotor">
      <div class="el-divider is-left tf-divider">
        <span class="el-divider-label">
          CAN 与达妙电机配置 (DM Motor)
          <a
            v-if="meta.docUrl"
            :href="meta.docUrl"
            target="_blank"
            rel="noopener noreferrer"
            class="doc-link"
          >
            {{ meta.docLabel }} ↗
          </a>
        </span>
      </div>

      <div class="tf-rows">
        <div class="tf-row">
          <label class="tf-row-lbl">CAN 接口 (CAN Port)</label>
          <div class="tf-row-ctrl">
            <div class="radio-group">
              <span
                class="radio-opt"
                :class="{ 'is-active': task.canInst === 1, 'is-disabled': Boolean(forcedCanInst) }"
                @click="!forcedCanInst && (task.canInst = 1)"
              >
                <span class="radio-dot" />
                <span class="mono">CAN1</span>
              </span>
              <span
                class="radio-opt"
                :class="{ 'is-active': task.canInst === 2, 'is-disabled': Boolean(forcedCanInst) }"
                @click="!forcedCanInst && (task.canInst = 2)"
              >
                <span class="radio-dot" />
                <span class="mono">CAN2</span>
              </span>
            </div>
            <span class="chip mono">1 Mbit/s</span>
          </div>
        </div>

        <div class="tf-row">
          <label class="tf-row-lbl">控制模式 (Control Type)</label>
          <div class="tf-row-ctrl">
            <select v-model.number="task.controlType" class="field-select tf-select-wide">
              <option v-for="opt in DM_CONTROL_TYPE_OPTIONS" :key="opt.value" :value="opt.value">
                {{ opt.label }}
              </option>
            </select>
          </div>
        </div>

        <div class="tf-row">
          <label class="tf-row-lbl">CAN ID / Master ID</label>
          <div class="tf-row-ctrl tf-inline-pair">
            <div class="mini-field">
              <span class="mini-lbl">Slave</span>
              <HexInput v-model="task.canId" :min-digits="2" class="hex-sm" />
            </div>
            <div class="mini-field">
              <span class="mini-lbl">Master</span>
              <HexInput v-model="task.masterId" :min-digits="2" class="hex-sm" />
            </div>
          </div>
        </div>

        <div class="tf-row">
          <label class="tf-row-lbl">量程参数 (P / V / T Max)</label>
          <div class="tf-row-ctrl tf-triple">
            <div class="input-group">
              <input v-model.number="task.pMax" type="number" step="0.5" min="0.1" class="field-input mono" />
              <span class="input-suffix mono">P rad</span>
            </div>
            <div class="input-group">
              <input v-model.number="task.vMax" type="number" step="1" min="0.1" class="field-input mono" />
              <span class="input-suffix mono">V rad/s</span>
            </div>
            <div class="input-group">
              <input v-model.number="task.tMax" type="number" step="1" min="0.1" class="field-input mono" />
              <span class="input-suffix mono">T N·m</span>
            </div>
          </div>
        </div>
      </div>
    </template>

    <!-- LkTech Motor -->
    <template v-else-if="task.typeId === TaskTypeId.LkMotor">
      <div class="el-divider is-left tf-divider">
        <span class="el-divider-label">
          CAN 与瓴控电机配置 (LkTech Motor)
          <a
            v-if="meta.docUrl"
            :href="meta.docUrl"
            target="_blank"
            rel="noopener noreferrer"
            class="doc-link"
          >
            {{ meta.docLabel }} ↗
          </a>
        </span>
      </div>

      <div class="tf-rows">
        <div class="tf-row">
          <label class="tf-row-lbl">CAN 接口 (CAN Port)</label>
          <div class="tf-row-ctrl">
            <div class="radio-group">
              <span
                class="radio-opt"
                :class="{ 'is-active': task.canInst === 1, 'is-disabled': Boolean(forcedCanInst) }"
                @click="!forcedCanInst && (task.canInst = 1)"
              >
                <span class="radio-dot" />
                <span class="mono">CAN1</span>
              </span>
              <span
                class="radio-opt"
                :class="{ 'is-active': task.canInst === 2, 'is-disabled': Boolean(forcedCanInst) }"
                @click="!forcedCanInst && (task.canInst = 2)"
              >
                <span class="radio-dot" />
                <span class="mono">CAN2</span>
              </span>
            </div>
          </div>
        </div>

        <div class="tf-row">
          <label class="tf-row-lbl">控制模式 (Control Type)</label>
          <div class="tf-row-ctrl">
            <select v-model.number="task.controlType" class="field-select tf-select-wide">
              <option v-for="opt in LK_CONTROL_TYPE_OPTIONS" :key="opt.value" :value="opt.value">
                {{ opt.label }}
              </option>
            </select>
          </div>
        </div>

        <div class="tf-row">
          <label class="tf-row-lbl">单机 CAN ID</label>
          <div class="tf-row-ctrl tf-narrow">
            <HexInput v-if="task.controlType !== 8" v-model="task.canPacketId" :min-digits="3" />
            <span v-else class="inline-note mono">固定 0x280 广播控制 1..4 号电机</span>
          </div>
        </div>
      </div>
    </template>

    <!-- DD Motor -->
    <template v-else-if="task.typeId === TaskTypeId.DdMotor">
      <div class="el-divider is-left tf-divider">
        <span class="el-divider-label">CAN 与本末直驱电机 (DD Motor)</span>
      </div>

      <div class="tf-rows">
        <div class="tf-row">
          <label class="tf-row-lbl">CAN 接口与波特率</label>
          <div class="tf-row-ctrl tf-inline-wrap">
            <div class="radio-group">
              <span
                class="radio-opt"
                :class="{ 'is-active': task.canInst === 1, 'is-disabled': Boolean(forcedCanInst) }"
                @click="!forcedCanInst && (task.canInst = 1)"
              >
                <span class="radio-dot" />
                <span class="mono">CAN1</span>
              </span>
              <span
                class="radio-opt"
                :class="{ 'is-active': task.canInst === 2, 'is-disabled': Boolean(forcedCanInst) }"
                @click="!forcedCanInst && (task.canInst = 2)"
              >
                <span class="radio-dot" />
                <span class="mono">CAN2</span>
              </span>
            </div>
            <select v-model.number="task.canBaudrate" class="field-select tf-select-sm">
              <option v-for="opt in DD_BAUDRATE_OPTIONS" :key="opt.value" :value="opt.value">
                {{ opt.label }}
              </option>
            </select>
          </div>
        </div>

        <div class="tf-row">
          <label class="tf-row-lbl">控制帧 Packet ID</label>
          <div class="tf-row-ctrl tf-narrow">
            <HexInput v-model="task.canPacketId" :min-digits="2" />
          </div>
        </div>
      </div>

      <div class="motor-list">
        <div
          v-for="(slot, idx) in task.motors"
          :key="idx"
          class="motor-card"
          :class="{ 'is-off': !slot.enabled }"
        >
          <div class="motor-card-row">
            <div class="motor-slot-head">
              <button
                type="button"
                role="switch"
                :aria-checked="slot.enabled"
                class="ui-switch"
                :class="{ 'is-on': slot.enabled }"
                @click="slot.enabled = !slot.enabled"
              />
              <span class="mono slot-name">DD {{ idx + 1 }}</span>
              <span v-if="!slot.enabled" class="slot-off-txt">未启用</span>
            </div>

            <div v-if="slot.enabled" class="motor-inline-ctrls">
              <div class="mini-field">
                <span class="mini-lbl">反馈 ID</span>
                <HexInput v-model="slot.can_id" :min-digits="2" class="hex-sm" />
              </div>
              <div class="mini-field mini-ctrl-type">
                <span class="mini-lbl">模式</span>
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
    </template>

    <!-- HIPNUC IMU -->
    <template v-else-if="task.typeId === TaskTypeId.HipnucImuCan">
      <div class="el-divider is-left tf-divider">
        <span class="el-divider-label">CAN 与超核 IMU 配置</span>
      </div>
      <div class="tf-rows">
        <div class="tf-row">
          <label class="tf-row-lbl">CAN 接口 (CAN Port)</label>
          <div class="tf-row-ctrl">
            <div class="radio-group">
              <span
                class="radio-opt"
                :class="{ 'is-active': task.canInst === 1, 'is-disabled': Boolean(forcedCanInst) }"
                @click="!forcedCanInst && (task.canInst = 1)"
              >
                <span class="radio-dot" />
                <span class="mono">CAN1</span>
              </span>
              <span
                class="radio-opt"
                :class="{ 'is-active': task.canInst === 2, 'is-disabled': Boolean(forcedCanInst) }"
                @click="!forcedCanInst && (task.canInst = 2)"
              >
                <span class="radio-dot" />
                <span class="mono">CAN2</span>
              </span>
            </div>
          </div>
        </div>

        <div class="tf-row">
          <label class="tf-row-lbl">CAN 报文 ID (1 / 2 / 3)</label>
          <div class="tf-row-ctrl tf-triple">
            <div class="mini-field">
              <span class="mini-lbl">四元数</span>
              <HexInput v-model="task.packet1Id" :min-digits="3" />
            </div>
            <div class="mini-field">
              <span class="mini-lbl">加速度</span>
              <HexInput v-model="task.packet2Id" :min-digits="3" />
            </div>
            <div class="mini-field">
              <span class="mini-lbl">角速度</span>
              <HexInput v-model="task.packet3Id" :min-digits="3" />
            </div>
          </div>
        </div>

        <div class="tf-row">
          <label class="tf-row-lbl">ROS 2 Frame Name</label>
          <div class="tf-row-ctrl tf-narrow">
            <input v-model="task.frameName" type="text" placeholder="imu_link" class="field-input mono" />
          </div>
        </div>
      </div>
    </template>

    <!-- SuperCap -->
    <template v-else-if="task.typeId === TaskTypeId.SuperCap">
      <div class="el-divider is-left tf-divider">
        <span class="el-divider-label">CAN 与超级电容配置</span>
      </div>
      <div class="tf-rows">
        <div class="tf-row">
          <label class="tf-row-lbl">CAN 接口 (CAN Port)</label>
          <div class="tf-row-ctrl">
            <div class="radio-group">
              <span
                class="radio-opt"
                :class="{ 'is-active': task.canInst === 1, 'is-disabled': Boolean(forcedCanInst) }"
                @click="!forcedCanInst && (task.canInst = 1)"
              >
                <span class="radio-dot" />
                <span class="mono">CAN1</span>
              </span>
              <span
                class="radio-opt"
                :class="{ 'is-active': task.canInst === 2, 'is-disabled': Boolean(forcedCanInst) }"
                @click="!forcedCanInst && (task.canInst = 2)"
              >
                <span class="radio-dot" />
                <span class="mono">CAN2</span>
              </span>
            </div>
          </div>
        </div>

        <div class="tf-row">
          <label class="tf-row-lbl">通信 Packet ID</label>
          <div class="tf-row-ctrl tf-inline-pair">
            <div class="mini-field">
              <span class="mini-lbl">Chassis → Cap</span>
              <HexInput v-model="task.chassisToCapId" :min-digits="3" class="hex-sm" />
            </div>
            <div class="mini-field">
              <span class="mini-lbl">Cap → Chassis</span>
              <HexInput v-model="task.capToChassisId" :min-digits="3" class="hex-sm" />
            </div>
          </div>
        </div>
      </div>
    </template>

    <!-- MS5837 -->
    <template v-else-if="task.typeId === TaskTypeId.Ms5837">
      <div class="el-divider is-left tf-divider">
        <span class="el-divider-label">I2C 与 MS5837-30BA 配置</span>
      </div>
      <div class="tf-rows">
        <div class="tf-row">
          <label class="tf-row-lbl">I2C 总线</label>
          <div class="tf-row-ctrl">
            <span class="radio-opt is-active" @click="task.i2cId = 3">
              <span class="radio-dot" />
              <span class="mono">I2C3</span>
            </span>
          </div>
        </div>
        <div class="tf-row">
          <label class="tf-row-lbl">过采样率 (OSR)</label>
          <div class="tf-row-ctrl tf-narrow">
            <select v-model.number="task.osrId" class="field-select mono">
              <option v-for="opt in MS5837_OSR_OPTIONS" :key="opt.value" :value="opt.value">
                {{ opt.label }}
              </option>
            </select>
          </div>
        </div>
      </div>
    </template>

    <!-- DSHOT -->
    <template v-else-if="task.typeId === TaskTypeId.Dshot">
      <div class="el-divider is-left tf-divider">
        <span class="el-divider-label">TIM 配置 (DSHOT600)</span>
      </div>
      <div class="tf-rows">
        <div class="tf-row">
          <label class="tf-row-lbl">TIM 端口 (Port)</label>
          <div class="tf-row-ctrl">
            <div class="radio-group">
              <span class="radio-opt" :class="{ 'is-active': task.dshotId === 1 }" @click="task.dshotId = 1">
                <span class="radio-dot" />
                <span>Port 1</span>
              </span>
              <span class="radio-opt" :class="{ 'is-active': task.dshotId === 2 }" @click="task.dshotId = 2">
                <span class="radio-dot" />
                <span>Port 2</span>
              </span>
            </div>
          </div>
        </div>
        <div class="tf-row">
          <label class="tf-row-lbl">初始油门值 (0..2047)</label>
          <div class="tf-row-ctrl tf-narrow">
            <input v-model.number="task.initValue" type="number" min="0" max="2047" class="field-input mono" />
          </div>
        </div>
      </div>
    </template>

    <!-- OnBoard PWM -->
    <template v-else-if="task.typeId === TaskTypeId.OnBoardPwm">
      <div class="el-divider is-left tf-divider">
        <span class="el-divider-label">TIM 配置 (OnBoard PWM)</span>
      </div>
      <div class="tf-rows">
        <div class="tf-row">
          <label class="tf-row-lbl">TIM 端口 (Port)</label>
          <div class="tf-row-ctrl">
            <div class="radio-group">
              <span class="radio-opt" :class="{ 'is-active': task.portId === 1 }" @click="task.portId = 1">
                <span class="radio-dot" />
                <span>Port 1</span>
              </span>
              <span class="radio-opt" :class="{ 'is-active': task.portId === 2 }" @click="task.portId = 2">
                <span class="radio-dot" />
                <span>Port 2</span>
              </span>
            </div>
          </div>
        </div>
        <div class="tf-row">
          <label class="tf-row-lbl">周期 / 初始脉宽</label>
          <div class="tf-row-ctrl tf-inline-pair">
            <div class="input-group">
              <input v-model.number="task.pwmPeriod" type="number" min="100" max="65535" step="1000" class="field-input mono" />
              <span class="input-suffix mono">周期 µs</span>
            </div>
            <div class="input-group">
              <input v-model.number="task.initValue" type="number" min="0" max="65535" step="50" class="field-input mono" />
              <span class="input-suffix mono">初值 µs</span>
            </div>
          </div>
        </div>
      </div>
    </template>

    <!-- External PWM -->
    <template v-else-if="task.typeId === TaskTypeId.ExternalPwm">
      <div class="el-divider is-left tf-divider">
        <span class="el-divider-label">UART 外置 PWM 配置</span>
      </div>
      <div class="tf-rows">
        <div class="tf-row">
          <label class="tf-row-lbl">UART 接口与通道数</label>
          <div class="tf-row-ctrl tf-inline-wrap">
            <div class="radio-group">
              <span class="radio-opt" :class="{ 'is-active': task.uartId === 1 }" @click="task.uartId = 1">
                <span class="radio-dot" />
                <span class="mono">UART1</span>
              </span>
              <span class="radio-opt" :class="{ 'is-active': task.uartId === 4 }" @click="task.uartId = 4">
                <span class="radio-dot" />
                <span class="mono">UART4</span>
              </span>
            </div>
            <div class="input-group tf-ch-input">
              <input v-model.number="task.channelNum" type="number" min="1" max="16" class="field-input mono" />
              <span class="input-suffix mono">路 (1..16)</span>
            </div>
          </div>
        </div>
        <div class="tf-row">
          <label class="tf-row-lbl">周期 / 初始脉宽</label>
          <div class="tf-row-ctrl tf-inline-pair">
            <div class="input-group">
              <input v-model.number="task.pwmPeriod" type="number" min="100" max="65535" step="1000" class="field-input mono" />
              <span class="input-suffix mono">周期 µs</span>
            </div>
            <div class="input-group">
              <input v-model.number="task.initValue" type="number" min="0" max="65535" step="50" class="field-input mono" />
              <span class="input-suffix mono">初值 µs</span>
            </div>
          </div>
        </div>
      </div>
    </template>

    <!-- 3. ROS 2 Topics & Optional Message Definition -->
    <div class="el-divider is-left tf-divider">
      <span class="el-divider-label">
        ROS 2 话题配置
        <button
          type="button"
          class="btn btn-ghost btn-xs schema-toggle"
          @click="showRos2Schema = !showRos2Schema"
        >
          {{ showRos2Schema ? '收起消息结构 ▴' : '查看消息结构 ▾' }}
        </button>
      </span>
    </div>

    <div class="tf-rows">
      <div v-if="meta.hasRead" class="tf-row">
        <label class="tf-row-lbl">发布话题 <span class="mono lbl-code">pub_topic</span></label>
        <div class="tf-row-ctrl">
          <input
            v-model="task.pubTopic"
            type="text"
            :placeholder="defaultPubPlaceholder"
            spellcheck="false"
            class="field-input mono"
          />
        </div>
      </div>

      <div v-if="meta.hasWrite" class="tf-row">
        <label class="tf-row-lbl">订阅话题 <span class="mono lbl-code">sub_topic</span></label>
        <div class="tf-row-ctrl">
          <input
            v-model="task.subTopic"
            type="text"
            :placeholder="defaultSubPlaceholder"
            spellcheck="false"
            class="field-input mono"
          />
        </div>
      </div>
    </div>

    <div v-if="showRos2Schema" class="schema-stack">
      <div v-for="msg in meta.ros2Messages" :key="msg.msgType" class="schema-block">
        <div class="schema-head">
          <span class="chip" :class="msg.direction.startsWith('Read') ? 'chip-tx' : 'chip-rx'">
            {{ msg.direction }}
          </span>
          <span class="chip chip-accent mono">{{ msg.msgType }}</span>
        </div>
        <div class="schema-fields">
          <div v-for="f in msg.fields" :key="f.name" class="schema-field-row">
            <span class="mono sf-name">{{ f.name }}</span>
            <span class="chip chip-accent mono sf-type">{{ f.type }}</span>
            <span class="sf-desc">{{ f.desc }}</span>
          </div>
        </div>
      </div>
    </div>
  </div>
</template>

<style scoped>
.tf-root {
  display: flex;
  flex-direction: column;
  gap: 8px;
  padding: 4px 8px 8px;
}

.tf-divider {
  margin: 12px 0 8px;
  font-size: 12.5px;
}

.tf-divider:first-child {
  margin-top: 2px;
}

.doc-link {
  font-size: 12px;
  color: var(--accent);
  text-decoration: none;
  font-weight: 500;
  margin-left: 6px;
}

.doc-link:hover {
  text-decoration: underline;
}

.schema-toggle {
  margin-left: 6px;
  color: var(--accent);
}

.tf-rows {
  display: flex;
  flex-direction: column;
  gap: 10px;
}

.tf-row {
  display: grid;
  grid-template-columns: 200px minmax(0, 1fr);
  align-items: center;
  gap: 12px;
}

.tf-row-lbl {
  font-size: 13px;
  color: var(--ink-secondary);
  white-space: nowrap;
}

.lbl-code {
  font-size: 11px;
  color: var(--ink-faint);
  margin-left: 3px;
}

.tf-row-ctrl {
  display: flex;
  align-items: center;
  gap: 10px;
  min-width: 0;
}

.tf-narrow {
  max-width: 220px;
}

.tf-select-wide {
  max-width: 380px;
}

.tf-select-sm {
  width: 150px;
}

.tf-ch-input {
  width: 165px;
}

.tf-inline-wrap {
  flex-wrap: wrap;
}

.tf-inline-pair {
  display: grid;
  grid-template-columns: repeat(2, minmax(150px, 210px));
  gap: 10px;
}

.tf-triple {
  display: grid;
  grid-template-columns: repeat(3, minmax(120px, 175px));
  gap: 8px;
}

.inline-note {
  font-size: 12px;
  color: var(--ink-muted);
  padding: 5px 10px;
  background: var(--bg-subtle);
  border: 1px solid var(--border-subtle);
  border-radius: var(--radius-sm);
}

/* Motor Cards */
.motor-list {
  display: flex;
  flex-direction: column;
  gap: 8px;
  margin-top: 6px;
}

.motor-card {
  border: 1px solid var(--border-subtle);
  border-radius: var(--radius-md);
  background: var(--bg-panel);
  padding: 8px 12px;
  transition: border-color 0.12s ease;
}

.motor-card.is-off {
  background: var(--bg-subtle);
  opacity: 0.78;
}

.motor-card-row {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 12px;
  flex-wrap: wrap;
}

.motor-slot-head {
  display: flex;
  align-items: center;
  gap: 8px;
}

.slot-name {
  font-size: 12.5px;
  font-weight: 600;
  color: var(--ink-primary);
  min-width: 56px;
}

.slot-off-txt {
  font-size: 12px;
  color: var(--ink-faint);
}

.motor-inline-ctrls {
  display: flex;
  align-items: center;
  gap: 12px;
  flex: 1;
  justify-content: flex-end;
  flex-wrap: wrap;
}

.mini-field {
  display: flex;
  align-items: center;
  gap: 6px;
}

.mini-lbl {
  font-size: 12px;
  color: var(--ink-muted);
  white-space: nowrap;
}

.hex-sm {
  width: 88px;
  height: 28px;
}

.mini-ctrl-type .field-select {
  width: 270px;
  max-width: 100%;
  height: 28px;
  font-size: 12px;
}

/* PID Table */
.pid-box {
  margin-top: 8px;
  padding-top: 8px;
  border-top: 1px dashed var(--border-subtle);
  overflow-x: auto;
}

.pid-table {
  width: 100%;
  border-collapse: collapse;
  font-size: 12px;
}

.pid-table th {
  text-align: left;
  padding: 3px 6px;
  font-size: 11px;
  font-weight: 600;
  color: var(--ink-muted);
}

.pid-table td {
  padding: 3px 4px;
}

.pid-loop {
  white-space: nowrap;
  font-weight: 600;
  color: var(--ink-secondary);
  width: 96px;
}

.pid-bytes {
  font-weight: 400;
  font-size: 10.5px;
  color: var(--ink-faint);
}

.pid-input {
  width: 100%;
  min-width: 68px;
  height: 26px;
  padding: 0 7px;
  border: 1px solid var(--border-default);
  border-radius: var(--radius-xs);
  background: var(--bg-panel);
  color: var(--ink-primary);
  font-size: 12px;
  outline: none;
}

.pid-input:focus {
  border-color: var(--accent);
}

/* ROS2 Schema Preview */
.schema-stack {
  display: flex;
  flex-direction: column;
  gap: 10px;
  margin-top: 6px;
}

.schema-block {
  border: 1px solid var(--border-subtle);
  border-radius: var(--radius-md);
  background: var(--bg-subtle);
  padding: 10px 12px;
  display: flex;
  flex-direction: column;
  gap: 8px;
}

.schema-head {
  display: flex;
  align-items: center;
  gap: 8px;
}

.schema-fields {
  display: flex;
  flex-direction: column;
  gap: 5px;
}

.schema-field-row {
  display: grid;
  grid-template-columns: 165px 150px minmax(0, 1fr);
  align-items: center;
  gap: 8px;
  font-size: 12px;
}

.sf-name {
  color: var(--ink-primary);
  font-weight: 500;
}

.sf-type {
  justify-self: start;
}

.sf-desc {
  color: var(--ink-muted);
}

@media (max-width: 720px) {
  .tf-row {
    grid-template-columns: 1fr;
    gap: 5px;
  }

  .tf-inline-pair,
  .tf-triple {
    grid-template-columns: 1fr;
  }

  .schema-field-row {
    grid-template-columns: 1fr auto;
  }

  .sf-desc {
    grid-column: 1 / -1;
  }
}
</style>
