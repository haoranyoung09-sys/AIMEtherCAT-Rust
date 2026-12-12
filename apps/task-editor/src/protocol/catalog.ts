import {
  type ModuleSpec,
  type ModuleTypeCode,
  type PidParams,
  type TaskInstance,
  TaskTypeId,
} from './types'

export const MODULE_SPECS: Record<ModuleTypeCode, ModuleSpec> = {
  0x03: {
    code: 0x03,
    key: 'h750',
    name: 'H750 Universal Module',
    shortName: 'H750 (80/80B)',
    txPdoLimit: 80,
    rxPdoLimit: 80,
    minSwRev: 8,
  },
  0x04: {
    code: 0x04,
    key: 'h750_large',
    name: 'H750 Universal Module (Large PDO V.)',
    shortName: 'H750 Large (112/80B)',
    txPdoLimit: 112,
    rxPdoLimit: 80,
    minSwRev: 8,
  },
  0x05: {
    code: 0x05,
    key: 'hpm6e80',
    name: 'HPM6E80 Universal Module',
    shortName: 'HPM6E80 (80/80B)',
    txPdoLimit: 80,
    rxPdoLimit: 80,
    minSwRev: 1,
    allowedTaskTypes: [TaskTypeId.DjiMotor],
    forcedCanInst: 1,
    firmwareNote:
      'HPM6E80 Universal Module 当前固件仅启用 DJI Motor 任务，且仅使用单路 CAN (MCAN6 / CAN1)；其余暂未支持任务已禁用。',
  },
}

export const MODULE_LIST: ModuleSpec[] = [
  MODULE_SPECS[0x03],
  MODULE_SPECS[0x04],
  MODULE_SPECS[0x05],
]

export interface Ros2FieldSpec {
  type: string
  name: string
  desc: string
}

export interface Ros2MsgSpec {
  direction: 'Read (Pub)' | 'Write (Sub)'
  msgType: string
  fields: Ros2FieldSpec[]
}

export interface TaskMeta {
  typeId: TaskTypeId
  name: string
  shortLabel: string
  busLabel: string
  category: 'sensor' | 'actuator'
  color: string
  hasRead: boolean
  hasWrite: boolean
  docUrl?: string
  docLabel?: string
  ros2Messages: Ros2MsgSpec[]
}

export const TASK_CATALOG: Record<TaskTypeId, TaskMeta> = {
  [TaskTypeId.DjiRc]: {
    typeId: TaskTypeId.DjiRc,
    name: 'DJI RC',
    shortLabel: 'DJI RC',
    busLabel: 'DBUS',
    category: 'sensor',
    color: '#0f766e',
    hasRead: true,
    hasWrite: false,
    ros2Messages: [
      {
        direction: 'Read (Pub)',
        msgType: 'custom_msgs/ReadDJIRC',
        fields: [
          { type: 'uint8', name: 'online', desc: '遥控器在线状态 (0/1)' },
          { type: 'int16[4]', name: 'ch', desc: '摇杆 4 通道 (-660..660)' },
          { type: 'uint8[2]', name: 's', desc: '左右拨杆开关 (1/3/2)' },
          { type: 'int16', name: 'wheel', desc: '左上角拨轮 (-660..660)' },
          { type: 'int16[3]', name: 'mouse_xyz', desc: '鼠标 X/Y/Z 增量' },
          { type: 'uint8[2]', name: 'mouse_press', desc: '鼠标左右键' },
          { type: 'uint16', name: 'key', desc: '键盘位掩码' },
        ],
      },
    ],
  },
  [TaskTypeId.Vt13Rc]: {
    typeId: TaskTypeId.Vt13Rc,
    name: 'DJI VT13',
    shortLabel: 'VT13 RC',
    busLabel: 'UART',
    category: 'sensor',
    color: '#047857',
    hasRead: true,
    hasWrite: false,
    ros2Messages: [
      {
        direction: 'Read (Pub)',
        msgType: 'custom_msgs/ReadVT13RC',
        fields: [
          { type: 'uint8', name: 'online', desc: '图传链路在线状态' },
          { type: 'int16[4]', name: 'ch', desc: '4 通道摇杆' },
          { type: 'uint8', name: 'mode_sw', desc: '档位开关' },
          { type: 'uint8', name: 'buttons', desc: '功能按键与拨轮' },
          { type: 'int16[3]', name: 'mouse', desc: '鼠标位移与滚轮' },
          { type: 'uint16', name: 'key', desc: '键盘位掩码' },
        ],
      },
    ],
  },
  [TaskTypeId.SbusRc]: {
    typeId: TaskTypeId.SbusRc,
    name: 'SBUS RC',
    shortLabel: 'SBUS RC',
    busLabel: 'SBUS',
    category: 'sensor',
    color: '#0d9488',
    hasRead: true,
    hasWrite: false,
    ros2Messages: [
      {
        direction: 'Read (Pub)',
        msgType: 'custom_msgs/ReadSBUSRC',
        fields: [
          { type: 'uint8', name: 'online', desc: '在线状态' },
          { type: 'uint16[16]', name: 'ch', desc: '16 路 SBUS 通道值' },
          { type: 'uint8', name: 'flags', desc: '帧丢失/失控保护标志' },
        ],
      },
    ],
  },
  [TaskTypeId.HipnucImuCan]: {
    typeId: TaskTypeId.HipnucImuCan,
    name: 'HIPNUC IMU (CAN)',
    shortLabel: 'HIPNUC IMU',
    busLabel: 'CAN',
    category: 'sensor',
    color: '#0369a1',
    hasRead: true,
    hasWrite: false,
    ros2Messages: [
      {
        direction: 'Read (Pub)',
        msgType: 'sensor_msgs/Imu',
        fields: [
          { type: 'geometry_msgs/Quaternion', name: 'orientation', desc: '四元数 w/x/y/z (scale 0.0001)' },
          { type: 'geometry_msgs/Vector3', name: 'linear_acceleration', desc: '三轴线加速度 (scale 0.0048828)' },
          { type: 'geometry_msgs/Vector3', name: 'angular_velocity', desc: '三轴角速度 (scale 0.001)' },
        ],
      },
    ],
  },
  [TaskTypeId.SuperCap]: {
    typeId: TaskTypeId.SuperCap,
    name: 'SUPER CAP (CAN)',
    shortLabel: 'SUPER CAP',
    busLabel: 'CAN',
    category: 'sensor',
    color: '#1d4ed8',
    hasRead: true,
    hasWrite: true,
    ros2Messages: [
      {
        direction: 'Read (Pub)',
        msgType: 'custom_msgs/ReadSuperCap',
        fields: [
          { type: 'uint8', name: 'online', desc: '超级电容在线标志' },
          { type: 'bool', name: 'cap_valid', desc: '电容可用状态' },
          { type: 'uint8', name: 'cap_status', desc: '充放电/保护状态码 (0..8)' },
          { type: 'uint8', name: 'cap_remain_percentage', desc: '剩余电量百分比 (%)' },
          { type: 'uint8', name: 'chassis_power', desc: '底盘总功率 (W)' },
          { type: 'uint8', name: 'battery_voltage', desc: '电池电压 (V)' },
          { type: 'uint8', name: 'chassis_only_power', desc: '底盘实际功率 (W)' },
        ],
      },
      {
        direction: 'Write (Sub)',
        msgType: 'custom_msgs/WriteSuperCap',
        fields: [
          { type: 'uint8', name: 'cap_enable', desc: '使能超电输出 (0/1)' },
          { type: 'uint8', name: 'do_charge', desc: '允许充电 (0/1)' },
          { type: 'uint8', name: 'max_charge_power', desc: '最大充电功率 (W)' },
          { type: 'uint8', name: 'allow_charge_power', desc: '裁判系统功率上限 (W)' },
        ],
      },
    ],
  },
  [TaskTypeId.Ms5837]: {
    typeId: TaskTypeId.Ms5837,
    name: 'MS5837 (30BA)',
    shortLabel: 'MS5837',
    busLabel: 'I2C',
    category: 'sensor',
    color: '#0284c7',
    hasRead: true,
    hasWrite: false,
    ros2Messages: [
      {
        direction: 'Read (Pub)',
        msgType: 'custom_msgs/ReadMS5837BA30',
        fields: [
          { type: 'bool', name: 'online', desc: '传感器在线状态' },
          { type: 'float64', name: 'temperature', desc: '温度 (°C)' },
          { type: 'float64', name: 'pressure', desc: '气压/水压 (mbar)' },
        ],
      },
    ],
  },
  [TaskTypeId.CanPmu]: {
    typeId: TaskTypeId.CanPmu,
    name: 'PMU (CAN)',
    shortLabel: 'CAN PMU',
    busLabel: 'UAVCAN',
    category: 'sensor',
    color: '#15803d',
    hasRead: true,
    hasWrite: false,
    ros2Messages: [
      {
        direction: 'Read (Pub)',
        msgType: 'custom_msgs/ReadCANPMU',
        fields: [
          { type: 'bool', name: 'online', desc: 'PMU 在线状态' },
          { type: 'float32', name: 'temperature', desc: '温度 (°C, IEEE-754 f16)' },
          { type: 'float32', name: 'voltage', desc: '母线电压 (V, f16)' },
          { type: 'float32', name: 'current', desc: '母线电流 (A, f16)' },
        ],
      },
    ],
  },
  [TaskTypeId.DjiMotor]: {
    typeId: TaskTypeId.DjiMotor,
    name: 'DJI Motor',
    shortLabel: 'DJI Motor',
    busLabel: 'CAN',
    category: 'actuator',
    color: '#c2410c',
    hasRead: true,
    hasWrite: true,
    docUrl: 'https://www.robomaster.com/zh-CN/products/components/general',
    docLabel: 'RoboMaster 电机手册',
    ros2Messages: [
      {
        direction: 'Read (Pub)',
        msgType: 'custom_msgs/ReadDJIMotor',
        fields: [
          { type: 'uint8[4]', name: 'online', desc: '1..4 号电机在线状态' },
          { type: 'uint16[4]', name: 'ecd', desc: '机械编码器角度 (0..8191)' },
          { type: 'int16[4]', name: 'rpm', desc: '转子转速 (RPM)' },
          { type: 'int16[4]', name: 'current', desc: '实际转矩电流' },
          { type: 'uint8[4]', name: 'temperature', desc: '电机温度 (°C)' },
          { type: 'uint8[4]', name: 'error_code', desc: '固件错误码' },
        ],
      },
      {
        direction: 'Write (Sub)',
        msgType: 'custom_msgs/WriteDJIMotor',
        fields: [
          { type: 'uint8[4]', name: 'enable', desc: '各槽位使能 (0/1)' },
          { type: 'int16[4]', name: 'cmd', desc: '电流 / 速度 / 单圈角度目标值' },
        ],
      },
    ],
  },
  [TaskTypeId.DmMotor]: {
    typeId: TaskTypeId.DmMotor,
    name: 'DM Motor',
    shortLabel: 'DM Motor',
    busLabel: 'CAN',
    category: 'actuator',
    color: '#b91c1c',
    hasRead: true,
    hasWrite: true,
    docUrl: 'https://gl1po2nscb.feishu.cn/wiki/MZ32w0qnnizTpOkNvAZcJ9SlnXb',
    docLabel: '达妙电机开发文档',
    ros2Messages: [
      {
        direction: 'Read (Pub)',
        msgType: 'custom_msgs/ReadDmMotor',
        fields: [
          { type: 'uint8', name: 'online', desc: '在线标志' },
          { type: 'uint8', name: 'state', desc: '状态码 (0=失能, 1=使能, 8..E=故障)' },
          { type: 'float32', name: 'position', desc: '位置 (rad)' },
          { type: 'float32', name: 'velocity', desc: '速度 (rad/s)' },
          { type: 'float32', name: 'torque', desc: '力矩 (N·m)' },
          { type: 'uint8', name: 't_mos / t_rotor', desc: 'MOS 与转子温度 (°C)' },
        ],
      },
      {
        direction: 'Write (Sub)',
        msgType: 'custom_msgs/WriteDmMotor*',
        fields: [
          { type: 'uint8', name: 'enable', desc: '电机使能 (0/1)' },
          { type: 'float32...', name: 'MIT / Pos+Speed / Speed', desc: '依模式为 9B (MIT/Pos) 或 5B (Speed)' },
        ],
      },
    ],
  },
  [TaskTypeId.DdMotor]: {
    typeId: TaskTypeId.DdMotor,
    name: 'DD Motor',
    shortLabel: 'DD Motor',
    busLabel: 'CAN',
    category: 'actuator',
    color: '#be185d',
    hasRead: true,
    hasWrite: true,
    ros2Messages: [
      {
        direction: 'Read (Pub)',
        msgType: 'custom_msgs/ReadDDMotor',
        fields: [
          { type: 'uint8[4]', name: 'online', desc: '在线状态' },
          { type: 'uint16[4]', name: 'ecd', desc: '编码器角度' },
          { type: 'int16[4]', name: 'rpm', desc: '转速' },
          { type: 'int16[4]', name: 'current', desc: '电流' },
          { type: 'uint8[4]', name: 'mode / error_code', desc: '模式与错误码' },
        ],
      },
      {
        direction: 'Write (Sub)',
        msgType: 'custom_msgs/WriteDDMotor',
        fields: [
          { type: 'uint8[4]', name: 'enable', desc: '电机使能' },
          { type: 'int16[4]', name: 'cmd', desc: '目标控制量' },
        ],
      },
    ],
  },
  [TaskTypeId.LkMotor]: {
    typeId: TaskTypeId.LkMotor,
    name: 'LkTech Motor',
    shortLabel: 'LkTech',
    busLabel: 'CAN',
    category: 'actuator',
    color: '#6d28d9',
    hasRead: true,
    hasWrite: true,
    docUrl: 'http://www.lkmotor.cn/Download.aspx?ClassID=47',
    docLabel: '瓴控电机协议下载',
    ros2Messages: [
      {
        direction: 'Read (Pub)',
        msgType: 'custom_msgs/ReadLkMotor / ReadLkMotorMulti',
        fields: [
          { type: 'uint8', name: 'online / enabled', desc: '在线与使能状态 (广播为 4 电机 × 8B)' },
          { type: 'int16', name: 'current / speed', desc: '电流与转速' },
          { type: 'uint16', name: 'encoder', desc: '编码器值' },
          { type: 'uint8', name: 'temperature', desc: '温度 (°C)' },
        ],
      },
      {
        direction: 'Write (Sub)',
        msgType: 'custom_msgs/WriteLkMotor*',
        fields: [
          { type: 'uint8', name: 'enable', desc: '单机使能标志 (广播模式为 4×i16 电流)' },
          { type: 'int16/int32/uint16', name: 'payload', desc: '按 8 种控制模式占 3..8 字节' },
        ],
      },
    ],
  },
  [TaskTypeId.Dshot]: {
    typeId: TaskTypeId.Dshot,
    name: 'DSHOT600',
    shortLabel: 'DSHOT600',
    busLabel: 'TIM',
    category: 'actuator',
    color: '#b45309',
    hasRead: false,
    hasWrite: true,
    ros2Messages: [
      {
        direction: 'Write (Sub)',
        msgType: 'custom_msgs/WriteDSHOT',
        fields: [{ type: 'uint16[4]', name: 'channels', desc: '4 路 DSHOT600 油门指令 (0..2047)' }],
      },
    ],
  },
  [TaskTypeId.OnBoardPwm]: {
    typeId: TaskTypeId.OnBoardPwm,
    name: 'OnBoard PWM',
    shortLabel: 'OnBoard PWM',
    busLabel: 'TIM',
    category: 'actuator',
    color: '#a16207',
    hasRead: false,
    hasWrite: true,
    ros2Messages: [
      {
        direction: 'Write (Sub)',
        msgType: 'custom_msgs/WriteOnBoardPWM',
        fields: [{ type: 'uint16[4]', name: 'channels', desc: '板载定时器 4 路 PWM 脉宽值' }],
      },
    ],
  },
  [TaskTypeId.ExternalPwm]: {
    typeId: TaskTypeId.ExternalPwm,
    name: 'ExternalBoard PWM',
    shortLabel: 'Ext PWM',
    busLabel: 'UART',
    category: 'actuator',
    color: '#9a3412',
    hasRead: false,
    hasWrite: true,
    ros2Messages: [
      {
        direction: 'Write (Sub)',
        msgType: 'custom_msgs/WriteExternalPWM',
        fields: [{ type: 'uint16[N]', name: 'channels', desc: '外置 UART 舵机板 1..16 路 PWM 值' }],
      },
    ],
  },
}

export const SENSOR_TASK_IDS: TaskTypeId[] = [
  TaskTypeId.DjiRc,
  TaskTypeId.Vt13Rc,
  TaskTypeId.SbusRc,
  TaskTypeId.HipnucImuCan,
  TaskTypeId.SuperCap,
  TaskTypeId.Ms5837,
  TaskTypeId.CanPmu,
]

export const ACTUATOR_TASK_IDS: TaskTypeId[] = [
  TaskTypeId.DjiMotor,
  TaskTypeId.DmMotor,
  TaskTypeId.DdMotor,
  TaskTypeId.LkMotor,
  TaskTypeId.Dshot,
  TaskTypeId.OnBoardPwm,
  TaskTypeId.ExternalPwm,
]

export const CONNECTION_LOST_OPTIONS = [
  { value: 0x01 as const, label: 'Keep Last (0x01) — 保持断线前最后状态' },
  { value: 0x02 as const, label: 'Reset to Default (0x02) — 安全归零/恢复初值' },
]

export const DJI_PACKET_ID_OPTIONS = [
  { value: 0x200, label: '0x200 (M3508/M2006 ID 1~4)' },
  { value: 0x1ff, label: '0x1FF (M3508/M2006 ID 5~8 / GM6020 电压 1~4)' },
  { value: 0x2ff, label: '0x2FF (GM6020 电压 ID 5~7)' },
  { value: 0x1fe, label: '0x1FE (GM6020 电流 ID 1~4)' },
  { value: 0x2fe, label: '0x2FE (GM6020 电流 ID 5~7)' },
]

export const DJI_CONTROL_TYPE_OPTIONS = [
  { value: 1 as const, label: 'Current / Voltage (0x01) — 直接电流/电压' },
  { value: 2 as const, label: 'Speed PID (0x02) — 下位机板载速度环' },
  { value: 3 as const, label: 'Single-Round Position PID (0x03) — 角度+速度串级环' },
]

export const DM_CONTROL_TYPE_OPTIONS = [
  { value: 1 as const, label: 'MIT Impedance (0x01) — RxPDO 9B' },
  { value: 2 as const, label: 'Position + Speed Limit (0x02) — RxPDO 9B' },
  { value: 3 as const, label: 'Speed (0x03) — RxPDO 5B' },
]

export const LK_CONTROL_TYPE_OPTIONS = [
  { value: 1 as const, label: '0x01 — Openloop Current (Tx 8B / Rx 3B)', broadcast: false },
  { value: 2 as const, label: '0x02 — Torque Closed-loop (Tx 8B / Rx 3B)', broadcast: false },
  { value: 3 as const, label: '0x03 — Speed w/ Torque Limit (Tx 8B / Rx 7B)', broadcast: false },
  { value: 4 as const, label: '0x04 — Multi-Round Position (Tx 8B / Rx 5B)', broadcast: false },
  { value: 5 as const, label: '0x05 — Multi-Round Pos w/ Speed Limit (Tx 8B / Rx 7B)', broadcast: false },
  { value: 6 as const, label: '0x06 — Single-Round Position (Tx 8B / Rx 6B)', broadcast: false },
  { value: 7 as const, label: '0x07 — Single-Round Pos w/ Speed Limit (Tx 8B / Rx 8B)', broadcast: false },
  { value: 8 as const, label: '0x08 — Broadcast Current 1..4 (Tx 32B / Rx 8B)', broadcast: true },
]

export const MS5837_OSR_OPTIONS = [
  { value: 1 as const, label: 'OSR 256 (0x01)' },
  { value: 2 as const, label: 'OSR 512 (0x02)' },
  { value: 3 as const, label: 'OSR 1024 (0x03)' },
  { value: 4 as const, label: 'OSR 2048 (0x04)' },
  { value: 5 as const, label: 'OSR 4096 (0x05)' },
  { value: 6 as const, label: 'OSR 8192 (0x06)' },
]

export const DD_BAUDRATE_OPTIONS = [
  { value: 1, label: '1 Mbps (0x01)' },
  { value: 2, label: '500 kbps (0x02)' },
]

export const DD_CONTROL_TYPE_OPTIONS = [
  { value: 1, label: 'Current / Openloop (0x01)' },
  { value: 2, label: 'Velocity Loop (0x02)' },
  { value: 3, label: 'Position Loop (0x03)' },
]

export function defaultPidParams(): PidParams {
  return {
    kp: 10.0,
    ki: 0.0,
    kd: 0.0,
    max_out: 10000.0,
    max_iout: 2000.0,
  }
}

/**
 * Matches `dji_motor_report_id` in `aim-ecat-protocol/src/devices/dji.rs`
 */
export function getDjiMotorReportId(ctrlPacketId: number, slotIndex1to4: number): number {
  switch (ctrlPacketId) {
    case 0x200:
      return 0x200 + slotIndex1to4
    case 0x2ff:
    case 0x2fe:
    case 0x1fe:
      return 0x204 + slotIndex1to4
    case 0x1ff:
      return slotIndex1to4 >= 1 && slotIndex1to4 <= 4
        ? 0x204 + slotIndex1to4
        : 0x200 + slotIndex1to4
    default:
      return 0x200 + slotIndex1to4
  }
}

export function generateUid(prefix = 'id'): string {
  return `${prefix}_${Math.random().toString(36).slice(2, 9)}`
}

export function createDefaultTask(
  typeId: TaskTypeId,
  slaveSn: string,
  appNumber: number,
  forcedCanInst?: 1 | 2,
): TaskInstance {
  const snClean = slaveSn.trim() || '10001'
  const base = {
    id: generateUid('task'),
    connectionLostReadAction: 0x02 as const,
    connectionLostWriteAction: 0x02 as const,
    pubTopic: `/ecat/sn${snClean}/app${appNumber}/read`,
    subTopic: `/ecat/sn${snClean}/app${appNumber}/write`,
  }
  const canInst: 1 | 2 = forcedCanInst ?? 1

  switch (typeId) {
    case TaskTypeId.DjiRc:
      return { ...base, typeId }
    case TaskTypeId.SbusRc:
      return { ...base, typeId }
    case TaskTypeId.Vt13Rc:
      return { ...base, typeId }
    case TaskTypeId.CanPmu:
      return { ...base, typeId }
    case TaskTypeId.HipnucImuCan:
      return {
        ...base,
        typeId,
        canInst,
        packet1Id: 0x181,
        packet2Id: 0x281,
        packet3Id: 0x381,
        frameName: 'imu_link',
      }
    case TaskTypeId.Ms5837:
      return {
        ...base,
        typeId,
        i2cId: 3,
        osrId: 5,
      }
    case TaskTypeId.SuperCap:
      return {
        ...base,
        typeId,
        canInst,
        chassisToCapId: 0x210,
        capToChassisId: 0x211,
      }
    case TaskTypeId.DjiMotor:
      return {
        ...base,
        typeId,
        controlPeriod: 1,
        canPacketId: 0x200,
        canInst,
        motors: [
          { enabled: true, can_id: 0x201, control_type: 1, speed_pid: defaultPidParams(), angle_pid: defaultPidParams() },
          { enabled: false, can_id: 0x202, control_type: 1, speed_pid: defaultPidParams(), angle_pid: defaultPidParams() },
          { enabled: false, can_id: 0x203, control_type: 1, speed_pid: defaultPidParams(), angle_pid: defaultPidParams() },
          { enabled: false, can_id: 0x204, control_type: 1, speed_pid: defaultPidParams(), angle_pid: defaultPidParams() },
        ],
      }
    case TaskTypeId.DmMotor:
      return {
        ...base,
        typeId,
        controlPeriod: 1,
        canId: 0x01,
        masterId: 0x11,
        canInst,
        controlType: 1,
        pMax: 12.5,
        vMax: 30.0,
        tMax: 10.0,
      }
    case TaskTypeId.LkMotor:
      return {
        ...base,
        typeId,
        controlPeriod: 1,
        controlType: 1,
        canPacketId: 0x141,
        canInst,
      }
    case TaskTypeId.DdMotor:
      return {
        ...base,
        typeId,
        canBaudrate: 1,
        controlPeriod: 1,
        canPacketId: 0x32,
        canInst,
        motors: [
          { enabled: true, can_id: 0x97, control_type: 1 },
          { enabled: false, can_id: 0x98, control_type: 1 },
          { enabled: false, can_id: 0x99, control_type: 1 },
          { enabled: false, can_id: 0x9a, control_type: 1 },
        ],
      }
    case TaskTypeId.Dshot:
      return {
        ...base,
        typeId,
        dshotId: 1,
        initValue: 0,
      }
    case TaskTypeId.OnBoardPwm:
      return {
        ...base,
        typeId,
        portId: 1,
        pwmPeriod: 20000,
        initValue: 1500,
      }
    case TaskTypeId.ExternalPwm:
      return {
        ...base,
        typeId,
        uartId: 1,
        pwmPeriod: 20000,
        channelNum: 4,
        initValue: 1500,
      }
  }
}

function hexTag(n: number, minDigits = 2): string {
  return `0x${Math.max(0, Math.floor(n)).toString(16).toUpperCase().padStart(minDigits, '0')}`
}

export function describeTaskSummary(task: TaskInstance): string {
  switch (task.typeId) {
    case TaskTypeId.DjiRc:
      return 'DBUS · 19B 遥控'
    case TaskTypeId.Vt13Rc:
      return 'UART · 图传链路'
    case TaskTypeId.SbusRc:
      return 'SBUS · 16 通道'
    case TaskTypeId.CanPmu:
      return 'UAVCAN · 母线遥测'
    case TaskTypeId.HipnucImuCan:
      return `CAN${task.canInst} · ${hexTag(task.packet1Id, 3)}/${hexTag(task.packet2Id, 3)}/${hexTag(task.packet3Id, 3)}`
    case TaskTypeId.SuperCap:
      return `CAN${task.canInst} · ${hexTag(task.chassisToCapId, 3)} ↔ ${hexTag(task.capToChassisId, 3)}`
    case TaskTypeId.Ms5837:
      return `I2C${task.i2cId} · OSR ${128 << task.osrId}`
    case TaskTypeId.DjiMotor: {
      const enabled = task.motors.filter((m) => m.enabled && m.can_id > 0).length
      return `CAN${task.canInst} · ${hexTag(task.canPacketId, 3)} · ${enabled}/4 电机`
    }
    case TaskTypeId.DmMotor: {
      const mode = task.controlType === 1 ? 'MIT' : task.controlType === 2 ? 'Pos+Vel' : 'Vel'
      return `CAN${task.canInst} · ${mode} · ${hexTag(task.canId, 2)}→${hexTag(task.masterId, 2)}`
    }
    case TaskTypeId.LkMotor: {
      if (task.controlType === 8) return `CAN${task.canInst} · 广播 0x280 (1..4)`
      return `CAN${task.canInst} · Mode 0x0${task.controlType} · ${hexTag(task.canPacketId, 3)}`
    }
    case TaskTypeId.DdMotor: {
      const enabled = task.motors.filter((m) => m.enabled && m.can_id > 0).length
      return `CAN${task.canInst} · ${hexTag(task.canPacketId, 2)} · ${enabled}/4 电机`
    }
    case TaskTypeId.Dshot:
      return `TIM Port ${task.dshotId} · 4ch`
    case TaskTypeId.OnBoardPwm:
      return `TIM Port ${task.portId} · ${task.pwmPeriod}µs`
    case TaskTypeId.ExternalPwm:
      return `UART${task.uartId} · ${task.channelNum}ch · ${task.pwmPeriod}µs`
  }
}
