export type ModuleTypeCode = 0x03 | 0x04 | 0x05

export type ExportMode = 'rust-full' | 'ecat-v2-pure'

export type ConnectionLostAction = 0x01 | 0x02

export enum TaskTypeId {
  DjiRc = 0x01,
  LkMotor = 0x02,
  HipnucImuCan = 0x03,
  Dshot = 0x04,
  DjiMotor = 0x05,
  OnBoardPwm = 0x06,
  ExternalPwm = 0x07,
  Ms5837 = 0x08,
  CanPmu = 0x0a,
  SbusRc = 0x0b,
  DmMotor = 0x0c,
  SuperCap = 0x0d,
  Vt13Rc = 0x0e,
  DdMotor = 0x0f,
}

export interface ModuleSpec {
  code: ModuleTypeCode
  key: 'h750' | 'h750_large' | 'hpm6e80'
  name: string
  shortName: string
  txPdoLimit: number
  rxPdoLimit: number
  minSwRev: number
  allowedTaskTypes?: TaskTypeId[]
  forcedCanInst?: 1 | 2
  firmwareNote?: string
}

export interface PidParams {
  kp: number
  ki: number
  kd: number
  max_out: number
  max_iout: number
}

export interface DjiMotorSlotConfig {
  enabled: boolean
  can_id: number
  control_type: 1 | 2 | 3
  speed_pid: PidParams
  angle_pid: PidParams
}

export interface DdMotorSlotConfig {
  enabled: boolean
  can_id: number
  control_type: number
}

export interface BaseTaskFields {
  id: string
  typeId: TaskTypeId
  connectionLostReadAction: ConnectionLostAction
  connectionLostWriteAction: ConnectionLostAction
  pubTopic: string
  subTopic: string
}

export interface DjiRcTask extends BaseTaskFields {
  typeId: TaskTypeId.DjiRc
}

export interface SbusRcTask extends BaseTaskFields {
  typeId: TaskTypeId.SbusRc
}

export interface Vt13RcTask extends BaseTaskFields {
  typeId: TaskTypeId.Vt13Rc
}

export interface CanPmuTask extends BaseTaskFields {
  typeId: TaskTypeId.CanPmu
}

export interface HipnucImuTask extends BaseTaskFields {
  typeId: TaskTypeId.HipnucImuCan
  canInst: 1 | 2
  packet1Id: number
  packet2Id: number
  packet3Id: number
  frameName: string
}

export interface Ms5837Task extends BaseTaskFields {
  typeId: TaskTypeId.Ms5837
  i2cId: number
  osrId: 1 | 2 | 3 | 4 | 5 | 6
}

export interface SuperCapTask extends BaseTaskFields {
  typeId: TaskTypeId.SuperCap
  canInst: 1 | 2
  chassisToCapId: number
  capToChassisId: number
}

export interface DjiMotorTask extends BaseTaskFields {
  typeId: TaskTypeId.DjiMotor
  controlPeriod: number
  canPacketId: number
  canInst: 1 | 2
  motors: [DjiMotorSlotConfig, DjiMotorSlotConfig, DjiMotorSlotConfig, DjiMotorSlotConfig]
}

export interface DmMotorTask extends BaseTaskFields {
  typeId: TaskTypeId.DmMotor
  controlPeriod: number
  canId: number
  masterId: number
  canInst: 1 | 2
  controlType: 1 | 2 | 3
  pMax: number
  vMax: number
  tMax: number
}

export interface LkMotorTask extends BaseTaskFields {
  typeId: TaskTypeId.LkMotor
  controlPeriod: number
  controlType: 1 | 2 | 3 | 4 | 5 | 6 | 7 | 8
  canPacketId: number
  canInst: 1 | 2
}

export interface DdMotorTask extends BaseTaskFields {
  typeId: TaskTypeId.DdMotor
  canBaudrate: number
  controlPeriod: number
  canPacketId: number
  canInst: 1 | 2
  motors: [DdMotorSlotConfig, DdMotorSlotConfig, DdMotorSlotConfig, DdMotorSlotConfig]
}

export interface DshotTask extends BaseTaskFields {
  typeId: TaskTypeId.Dshot
  dshotId: number
  initValue: number
}

export interface OnBoardPwmTask extends BaseTaskFields {
  typeId: TaskTypeId.OnBoardPwm
  portId: number
  pwmPeriod: number
  initValue: number
}

export interface ExternalPwmTask extends BaseTaskFields {
  typeId: TaskTypeId.ExternalPwm
  uartId: number
  pwmPeriod: number
  channelNum: number
  initValue: number
}

export type TaskInstance =
  | DjiRcTask
  | SbusRcTask
  | Vt13RcTask
  | CanPmuTask
  | HipnucImuTask
  | Ms5837Task
  | SuperCapTask
  | DjiMotorTask
  | DmMotorTask
  | LkMotorTask
  | DdMotorTask
  | DshotTask
  | OnBoardPwmTask
  | ExternalPwmTask

export interface SlaveInstance {
  id: string
  moduleType: ModuleTypeCode
  sn: string
  latencyPubTopic: string
  tasks: TaskInstance[]
}

export interface TopologySettings {
  interfaceName: string
  cycleUs: number
  watchdogTimeoutMs: number
  rtCpu: number | null
}

export interface DiagnosticItem {
  level: 'error' | 'warning'
  slaveId?: string
  slaveSn?: string
  taskId?: string
  appName?: string
  message: string
}

export interface PdoSlice {
  taskId: string
  appIndex: number
  appName: string
  taskType: TaskTypeId
  taskName: string
  color: string
  offset: number
  length: number
}

export interface CompiledTaskInfo {
  taskId: string
  appIndex: number
  appName: string
  typeId: TaskTypeId
  pdoReadOffset: number
  pdoReadLen: number
  pdoWriteOffset: number
  pdoWriteLen: number
  sdoOffset: number
  sdoBytesLen: number
}

export interface CompiledSlaveResult {
  slaveId: string
  slaveIndex: number
  sn: string
  moduleSpec: ModuleSpec
  sdoLen: number
  taskCount: number
  txPdoUsed: number
  rxPdoUsed: number
  txOverflow: boolean
  rxOverflow: boolean
  txSlices: PdoSlice[]
  rxSlices: PdoSlice[]
  tasks: CompiledTaskInfo[]
  argBuf: Uint8Array
  yamlSnippet: string
  diagnostics: DiagnosticItem[]
}

export interface CompiledTopologyResult {
  fullYaml: string
  slaves: CompiledSlaveResult[]
  diagnostics: DiagnosticItem[]
  hasErrors: boolean
  hasWarnings: boolean
}
