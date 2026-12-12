<script setup lang="ts">
import { computed } from 'vue'
import {
  CONNECTION_LOST_OPTIONS,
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
  <div class="task-form-root">
    <div v-if="meta.docUrl" class="doc-banner">
      <span>参考协议文档：</span>
      <a :href="meta.docUrl" target="_blank" rel="noopener noreferrer">
        {{ meta.docLabel || meta.docUrl }} ↗
      </a>
    </div>

    <div class="form-section">
      <div class="section-caption">任务基础与断线保护 (Task Configuration)</div>
      <el-form label-position="top" size="small" class="form-grid">
        <el-form-item v-if="meta.hasRead" label="断线遥测策略 (Report Lost Action)">
          <el-select v-model="task.connectionLostReadAction" style="width: 100%">
            <el-option
              v-for="opt in CONNECTION_LOST_OPTIONS"
              :key="opt.value"
              :label="opt.label"
              :value="opt.value"
            />
          </el-select>
        </el-form-item>

        <el-form-item v-if="meta.hasWrite" label="断线控制策略 (Control Lost Action)">
          <el-select v-model="task.connectionLostWriteAction" style="width: 100%">
            <el-option
              v-for="opt in CONNECTION_LOST_OPTIONS"
              :key="opt.value"
              :label="opt.label"
              :value="opt.value"
            />
          </el-select>
        </el-form-item>

        <el-form-item
          v-if="
            task.typeId === TaskTypeId.DjiMotor ||
            task.typeId === TaskTypeId.DmMotor ||
            task.typeId === TaskTypeId.LkMotor ||
            task.typeId === TaskTypeId.DdMotor
          "
          label="控制周期 Control Period (ms)"
        >
          <el-input-number
            v-model="task.controlPeriod"
            :min="1"
            :max="1000"
            controls-position="right"
            style="width: 100%"
          />
        </el-form-item>
      </el-form>
    </div>

    <!-- DJI Motor -->
    <div v-if="task.typeId === TaskTypeId.DjiMotor" class="form-section">
      <div class="section-caption">CAN 与大疆电机组配置 (DJI Motor 0x05)</div>
      <el-form label-position="top" size="small" class="form-grid">
        <el-form-item label="CAN 总线实例">
          <el-radio-group v-model="task.canInst" :disabled="Boolean(forcedCanInst)">
            <el-radio-button :value="1">
              {{ forcedCanInst === 1 ? 'CAN1 (JC6E80 MCAN6)' : 'CAN1' }}
            </el-radio-button>
            <el-radio-button :value="2">CAN2</el-radio-button>
          </el-radio-group>
        </el-form-item>

        <el-form-item label="控制帧 CAN Packet ID">
          <div class="inline-row">
            <el-select v-model="task.canPacketId" style="flex: 1">
              <el-option
                v-for="opt in DJI_PACKET_ID_OPTIONS"
                :key="opt.value"
                :label="opt.label"
                :value="opt.value"
              />
            </el-select>
            <el-button type="primary" plain @click="autoFillDjiReportIds(task)">
              自动填充反馈 ID
            </el-button>
          </div>
        </el-form-item>
      </el-form>

      <div class="motor-slots">
        <div
          v-for="(slot, idx) in task.motors"
          :key="idx"
          class="motor-slot-card"
          :class="{ 'slot-disabled': !slot.enabled }"
        >
          <div class="slot-header">
            <div class="slot-title">
              <el-switch v-model="slot.enabled" size="small" />
              <strong>Motor {{ idx + 1 }}</strong>
              <el-tag v-if="slot.enabled" size="small" type="warning" effect="plain">
                Tx 9B / Rx 3B
              </el-tag>
              <el-tag v-else size="small" type="info" effect="plain">未启用</el-tag>
            </div>
          </div>

          <div v-if="slot.enabled" class="slot-body">
            <el-form label-position="top" size="small" class="form-grid-compact">
              <el-form-item label="反馈 CAN ID">
                <HexInput v-model="slot.can_id" :min-digits="3" />
              </el-form-item>
              <el-form-item label="控制模式 (Control Type)">
                <el-select v-model="slot.control_type" style="width: 100%">
                  <el-option
                    v-for="opt in DJI_CONTROL_TYPE_OPTIONS"
                    :key="opt.value"
                    :label="opt.label"
                    :value="opt.value"
                  />
                </el-select>
              </el-form-item>
            </el-form>

            <div v-if="slot.control_type === 2 || slot.control_type === 3" class="pid-box">
              <div class="pid-title">速度环 Speed PID (SDO +20B)</div>
              <div class="pid-grid">
                <label><span>Kp</span><el-input-number v-model="slot.speed_pid.kp" :step="0.5" size="small" controls-position="right" /></label>
                <label><span>Ki</span><el-input-number v-model="slot.speed_pid.ki" :step="0.1" size="small" controls-position="right" /></label>
                <label><span>Kd</span><el-input-number v-model="slot.speed_pid.kd" :step="0.1" size="small" controls-position="right" /></label>
                <label><span>MaxOut</span><el-input-number v-model="slot.speed_pid.max_out" :step="500" size="small" controls-position="right" /></label>
                <label><span>MaxIOut</span><el-input-number v-model="slot.speed_pid.max_iout" :step="100" size="small" controls-position="right" /></label>
              </div>
            </div>

            <div v-if="slot.control_type === 3" class="pid-box">
              <div class="pid-title">角度环 Angle PID (SDO +20B)</div>
              <div class="pid-grid">
                <label><span>Kp</span><el-input-number v-model="slot.angle_pid.kp" :step="0.5" size="small" controls-position="right" /></label>
                <label><span>Ki</span><el-input-number v-model="slot.angle_pid.ki" :step="0.1" size="small" controls-position="right" /></label>
                <label><span>Kd</span><el-input-number v-model="slot.angle_pid.kd" :step="0.1" size="small" controls-position="right" /></label>
                <label><span>MaxOut</span><el-input-number v-model="slot.angle_pid.max_out" :step="500" size="small" controls-position="right" /></label>
                <label><span>MaxIOut</span><el-input-number v-model="slot.angle_pid.max_iout" :step="100" size="small" controls-position="right" /></label>
              </div>
            </div>
          </div>
        </div>
      </div>
    </div>

    <!-- DM Motor -->
    <div v-else-if="task.typeId === TaskTypeId.DmMotor" class="form-section">
      <div class="section-caption">CAN 与达妙电机配置 (DM Motor 0x0C)</div>
      <el-form label-position="top" size="small" class="form-grid">
        <el-form-item label="CAN 总线实例">
          <el-radio-group v-model="task.canInst" :disabled="Boolean(forcedCanInst)">
            <el-radio-button :value="1">CAN1</el-radio-button>
            <el-radio-button :value="2">CAN2</el-radio-button>
          </el-radio-group>
        </el-form-item>
        <el-form-item label="控制模式 (Control Type)">
          <el-select v-model="task.controlType" style="width: 100%">
            <el-option
              v-for="opt in DM_CONTROL_TYPE_OPTIONS"
              :key="opt.value"
              :label="opt.label"
              :value="opt.value"
            />
          </el-select>
        </el-form-item>
        <el-form-item label="电机 CAN ID (Slave ID)">
          <HexInput v-model="task.canId" :min-digits="2" />
        </el-form-item>
        <el-form-item label="主站反馈 ID (Master ID)">
          <HexInput v-model="task.masterId" :min-digits="2" />
        </el-form-item>
        <el-form-item label="Pmax (rad)">
          <el-input-number v-model="task.pMax" :step="0.5" :min="0.1" controls-position="right" style="width: 100%" />
        </el-form-item>
        <el-form-item label="Vmax (rad/s)">
          <el-input-number v-model="task.vMax" :step="1" :min="0.1" controls-position="right" style="width: 100%" />
        </el-form-item>
        <el-form-item label="Tmax (N·m)">
          <el-input-number v-model="task.tMax" :step="1" :min="0.1" controls-position="right" style="width: 100%" />
        </el-form-item>
      </el-form>
    </div>

    <!-- LkTech Motor -->
    <div v-else-if="task.typeId === TaskTypeId.LkMotor" class="form-section">
      <div class="section-caption">CAN 与瓴控电机配置 (LkTech Motor 0x02)</div>
      <el-form label-position="top" size="small" class="form-grid">
        <el-form-item label="CAN 总线实例">
          <el-radio-group v-model="task.canInst" :disabled="Boolean(forcedCanInst)">
            <el-radio-button :value="1">CAN1</el-radio-button>
            <el-radio-button :value="2">CAN2</el-radio-button>
          </el-radio-group>
        </el-form-item>
        <el-form-item label="控制模式 (Control Type)">
          <el-select v-model="task.controlType" style="width: 100%">
            <el-option
              v-for="opt in LK_CONTROL_TYPE_OPTIONS"
              :key="opt.value"
              :label="opt.label"
              :value="opt.value"
            />
          </el-select>
        </el-form-item>
        <el-form-item v-if="task.controlType !== 8" label="单机 CAN ID (0x140 + MotorID)">
          <HexInput v-model="task.canPacketId" :min-digits="3" />
        </el-form-item>
        <el-form-item v-else label="广播模式说明">
          <el-tag type="info">广播模式固定使用 0x280 同时控制 1..4 号电机，SDO 省略 Packet ID</el-tag>
        </el-form-item>
      </el-form>
    </div>

    <!-- DD Motor -->
    <div v-else-if="task.typeId === TaskTypeId.DdMotor" class="form-section">
      <div class="section-caption">CAN 与本末直驱电机配置 (DD Motor 0x0F)</div>
      <el-form label-position="top" size="small" class="form-grid">
        <el-form-item label="CAN 总线实例">
          <el-radio-group v-model="task.canInst" :disabled="Boolean(forcedCanInst)">
            <el-radio-button :value="1">CAN1</el-radio-button>
            <el-radio-button :value="2">CAN2</el-radio-button>
          </el-radio-group>
        </el-form-item>
        <el-form-item label="CAN 波特率">
          <el-select v-model="task.canBaudrate" style="width: 100%">
            <el-option
              v-for="opt in DD_BAUDRATE_OPTIONS"
              :key="opt.value"
              :label="opt.label"
              :value="opt.value"
            />
          </el-select>
        </el-form-item>
        <el-form-item label="控制帧 CAN Packet ID">
          <HexInput v-model="task.canPacketId" :min-digits="2" />
        </el-form-item>
      </el-form>

      <div class="motor-slots">
        <div
          v-for="(slot, idx) in task.motors"
          :key="idx"
          class="motor-slot-card"
          :class="{ 'slot-disabled': !slot.enabled }"
        >
          <div class="slot-header">
            <div class="slot-title">
              <el-switch v-model="slot.enabled" size="small" />
              <strong>DD Motor {{ idx + 1 }}</strong>
            </div>
          </div>
          <div v-if="slot.enabled" class="slot-body">
            <el-form label-position="top" size="small" class="form-grid-compact">
              <el-form-item label="反馈 CAN ID">
                <HexInput v-model="slot.can_id" :min-digits="2" />
              </el-form-item>
              <el-form-item label="控制模式">
                <el-select v-model="slot.control_type" style="width: 100%">
                  <el-option
                    v-for="opt in DD_CONTROL_TYPE_OPTIONS"
                    :key="opt.value"
                    :label="opt.label"
                    :value="opt.value"
                  />
                </el-select>
              </el-form-item>
            </el-form>
          </div>
        </div>
      </div>
    </div>

    <!-- HIPNUC IMU -->
    <div v-else-if="task.typeId === TaskTypeId.HipnucImuCan" class="form-section">
      <div class="section-caption">CAN 与超核 IMU 配置 (HI92 0x03)</div>
      <el-form label-position="top" size="small" class="form-grid">
        <el-form-item label="CAN 总线实例">
          <el-radio-group v-model="task.canInst" :disabled="Boolean(forcedCanInst)">
            <el-radio-button :value="1">CAN1</el-radio-button>
            <el-radio-button :value="2">CAN2</el-radio-button>
          </el-radio-group>
        </el-form-item>
        <el-form-item label="Packet 1 ID (四元数)">
          <HexInput v-model="task.packet1Id" :min-digits="3" />
        </el-form-item>
        <el-form-item label="Packet 2 ID (加速度)">
          <HexInput v-model="task.packet2Id" :min-digits="3" />
        </el-form-item>
        <el-form-item label="Packet 3 ID (角速度)">
          <HexInput v-model="task.packet3Id" :min-digits="3" />
        </el-form-item>
        <el-form-item label="ROS 2 Frame Name">
          <el-input v-model="task.frameName" placeholder="imu_link" />
        </el-form-item>
      </el-form>
    </div>

    <!-- SuperCap -->
    <div v-else-if="task.typeId === TaskTypeId.SuperCap" class="form-section">
      <div class="section-caption">CAN 与超级电容配置 (SuperCap 0x0D)</div>
      <el-form label-position="top" size="small" class="form-grid">
        <el-form-item label="CAN 总线实例">
          <el-radio-group v-model="task.canInst" :disabled="Boolean(forcedCanInst)">
            <el-radio-button :value="1">CAN1</el-radio-button>
            <el-radio-button :value="2">CAN2</el-radio-button>
          </el-radio-group>
        </el-form-item>
        <el-form-item label="Chassis → Cap ID">
          <HexInput v-model="task.chassisToCapId" :min-digits="3" />
        </el-form-item>
        <el-form-item label="Cap → Chassis ID">
          <HexInput v-model="task.capToChassisId" :min-digits="3" />
        </el-form-item>
      </el-form>
    </div>

    <!-- MS5837 -->
    <div v-else-if="task.typeId === TaskTypeId.Ms5837" class="form-section">
      <div class="section-caption">I2C 与 MS5837-30BA 配置 (0x08)</div>
      <el-form label-position="top" size="small" class="form-grid">
        <el-form-item label="I2C 外设编号">
          <el-radio-group v-model="task.i2cId">
            <el-radio-button :value="3">I2C3</el-radio-button>
          </el-radio-group>
        </el-form-item>
        <el-form-item label="过采样率 OSR">
          <el-select v-model="task.osrId" style="width: 100%">
            <el-option
              v-for="opt in MS5837_OSR_OPTIONS"
              :key="opt.value"
              :label="opt.label"
              :value="opt.value"
            />
          </el-select>
        </el-form-item>
      </el-form>
    </div>

    <!-- DSHOT -->
    <div v-else-if="task.typeId === TaskTypeId.Dshot" class="form-section">
      <div class="section-caption">TIM 与 DSHOT600 配置 (0x04)</div>
      <el-form label-position="top" size="small" class="form-grid">
        <el-form-item label="TIM 端口 (DSHOT ID)">
          <el-radio-group v-model="task.dshotId">
            <el-radio-button :value="1">Port 1</el-radio-button>
            <el-radio-button :value="2">Port 2</el-radio-button>
          </el-radio-group>
        </el-form-item>
        <el-form-item label="安全初始值 (Init Value)">
          <el-input-number v-model="task.initValue" :min="0" :max="2047" controls-position="right" style="width: 100%" />
        </el-form-item>
      </el-form>
    </div>

    <!-- OnBoard PWM -->
    <div v-else-if="task.typeId === TaskTypeId.OnBoardPwm" class="form-section">
      <div class="section-caption">TIM 与板载 PWM 配置 (0x06)</div>
      <el-form label-position="top" size="small" class="form-grid">
        <el-form-item label="TIM 端口 (Port ID)">
          <el-radio-group v-model="task.portId">
            <el-radio-button :value="1">Port 1</el-radio-button>
            <el-radio-button :value="2">Port 2</el-radio-button>
          </el-radio-group>
        </el-form-item>
        <el-form-item label="PWM 周期 Period (µs)">
          <el-input-number v-model="task.pwmPeriod" :min="100" :max="65535" :step="1000" controls-position="right" style="width: 100%" />
        </el-form-item>
        <el-form-item label="初始脉宽 Init Value (µs)">
          <el-input-number v-model="task.initValue" :min="0" :max="65535" :step="50" controls-position="right" style="width: 100%" />
        </el-form-item>
      </el-form>
    </div>

    <!-- External PWM -->
    <div v-else-if="task.typeId === TaskTypeId.ExternalPwm" class="form-section">
      <div class="section-caption">UART 与外置 16 路舵机板 PWM 配置 (0x07)</div>
      <el-form label-position="top" size="small" class="form-grid">
        <el-form-item label="UART 接口">
          <el-radio-group v-model="task.uartId">
            <el-radio-button :value="1">UART1</el-radio-button>
            <el-radio-button :value="4">UART4</el-radio-button>
          </el-radio-group>
        </el-form-item>
        <el-form-item label="启用通道数 (1..16)">
          <el-input-number v-model="task.channelNum" :min="1" :max="16" controls-position="right" style="width: 100%" />
        </el-form-item>
        <el-form-item label="PWM 周期 Period (µs)">
          <el-input-number v-model="task.pwmPeriod" :min="100" :max="65535" :step="1000" controls-position="right" style="width: 100%" />
        </el-form-item>
        <el-form-item label="初始脉宽 Init Value (µs)">
          <el-input-number v-model="task.initValue" :min="0" :max="65535" :step="50" controls-position="right" style="width: 100%" />
        </el-form-item>
      </el-form>
    </div>

    <!-- ROS 2 Topics -->
    <div class="form-section">
      <div class="section-caption">ROS 2 话题配置 (ROS 2 Configuration)</div>
      <el-form label-position="top" size="small" class="form-grid">
        <el-form-item v-if="meta.hasRead" label="发布话题 pub_topic (Slave → Master)">
          <el-input v-model="task.pubTopic" :placeholder="defaultPubPlaceholder" />
        </el-form-item>
        <el-form-item v-if="meta.hasWrite" label="订阅话题 sub_topic (Master → Slave)">
          <el-input v-model="task.subTopic" :placeholder="defaultSubPlaceholder" />
        </el-form-item>
      </el-form>
    </div>

    <!-- ROS 2 Message Definition Reference -->
    <el-collapse class="ros2-ref-collapse">
      <el-collapse-item title="查看 ROS 2 消息字段定义 (Message Definition)">
        <div v-for="msg in meta.ros2Messages" :key="msg.msgType" class="ros2-msg-block">
          <div class="ros2-msg-head">
            <el-tag :type="msg.direction.startsWith('Read') ? 'success' : 'warning'" size="small">
              {{ msg.direction }}
            </el-tag>
            <code class="mono">{{ msg.msgType }}</code>
          </div>
          <el-table :data="msg.fields" size="small" border stripe>
            <el-table-column prop="type" label="Type" width="210" class-name="mono" />
            <el-table-column prop="name" label="Field" width="180" class-name="mono" />
            <el-table-column prop="desc" label="说明" />
          </el-table>
        </div>
      </el-collapse-item>
    </el-collapse>
  </div>
</template>

<style scoped>
.task-form-root {
  padding: 12px 16px;
  background: var(--bg-subtle);
  border-radius: 8px;
  border: 1px solid var(--border-color);
  display: flex;
  flex-direction: column;
  gap: 14px;
}

.doc-banner {
  font-size: 12.5px;
  color: var(--text-secondary);
  background: #eff6ff;
  border: 1px solid #bfdbfe;
  padding: 6px 12px;
  border-radius: 6px;
}

.doc-banner a {
  color: #1d4ed8;
  font-weight: 600;
  text-decoration: none;
}

.doc-banner a:hover {
  text-decoration: underline;
}

.form-section {
  display: flex;
  flex-direction: column;
  gap: 4px;
}

.form-grid {
  display: grid;
  grid-template-columns: repeat(auto-fill, minmax(230px, 1fr));
  gap: 4px 16px;
}

.form-grid-compact {
  display: grid;
  grid-template-columns: repeat(auto-fill, minmax(180px, 1fr));
  gap: 4px 12px;
}

.inline-row {
  display: flex;
  gap: 8px;
  width: 100%;
}

.motor-slots {
  display: grid;
  grid-template-columns: repeat(auto-fill, minmax(300px, 1fr));
  gap: 10px;
  margin-top: 4px;
}

.motor-slot-card {
  background: #ffffff;
  border: 1px solid #cbd5e1;
  border-radius: 8px;
  padding: 10px 12px;
}

.motor-slot-card.slot-disabled {
  background: #f8fafc;
  border-style: dashed;
  opacity: 0.85;
}

.slot-header {
  display: flex;
  justify-content: space-between;
  align-items: center;
}

.slot-title {
  display: flex;
  align-items: center;
  gap: 8px;
  font-size: 13px;
}

.slot-body {
  margin-top: 10px;
  padding-top: 10px;
  border-top: 1px solid #e2e8f0;
  display: flex;
  flex-direction: column;
  gap: 8px;
}

.pid-box {
  background: #f8fafc;
  border: 1px solid #e2e8f0;
  border-radius: 6px;
  padding: 8px 10px;
}

.pid-title {
  font-size: 11.5px;
  font-weight: 600;
  color: var(--text-secondary);
  margin-bottom: 6px;
}

.pid-grid {
  display: grid;
  grid-template-columns: repeat(auto-fill, minmax(100px, 1fr));
  gap: 6px 8px;
}

.pid-grid label {
  display: flex;
  flex-direction: column;
  gap: 2px;
  font-size: 11px;
  color: var(--text-muted);
}

.pid-grid :deep(.el-input-number) {
  width: 100%;
}

.ros2-ref-collapse {
  border-radius: 6px;
  overflow: hidden;
  background: #ffffff;
}

.ros2-ref-collapse :deep(.el-collapse-item__header) {
  padding: 0 12px;
  font-size: 12.5px;
  font-weight: 600;
  color: var(--text-secondary);
}

.ros2-ref-collapse :deep(.el-collapse-item__content) {
  padding: 10px 12px;
}

.ros2-msg-block + .ros2-msg-block {
  margin-top: 12px;
}

.ros2-msg-head {
  display: flex;
  align-items: center;
  gap: 8px;
  margin-bottom: 6px;
  font-size: 12.5px;
}
</style>
