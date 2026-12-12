import yaml from 'js-yaml'
import { createDefaultTask, defaultPidParams, generateUid } from './catalog'
import {
  type ConnectionLostAction,
  type DdMotorTask,
  type DjiMotorTask,
  type DmMotorTask,
  type DshotTask,
  type ExternalPwmTask,
  type HipnucImuTask,
  type LkMotorTask,
  type ModuleTypeCode,
  type Ms5837Task,
  type OnBoardPwmTask,
  type PidParams,
  type SlaveInstance,
  type SuperCapTask,
  type TaskInstance,
  TaskTypeId,
  type TopologySettings,
} from './types'

function parseNumberScalar(raw: unknown): number {
  if (typeof raw === 'number') return raw
  if (typeof raw === 'string') {
    const s = raw.trim()
    if (/^0x[0-9a-f]+$/i.test(s)) return Number.parseInt(s.slice(2), 16)
    const n = Number(s)
    if (!Number.isNaN(n)) return n
  }
  return 0
}

const CUSTOM_TAGS = [
  '!uint8_t',
  '!int8_t',
  '!uint16_t',
  '!int16_t',
  '!uint32_t',
  '!int32_t',
  '!float',
  '!std::string',
].map(
  (tag) =>
    new yaml.Type(tag, {
      kind: 'scalar',
      construct: (data: string) => {
        if (tag === '!std::string') return String(data ?? '')
        return parseNumberScalar(data)
      },
    }),
)

const TASK_EDITOR_SCHEMA = yaml.DEFAULT_SCHEMA.extend(CUSTOM_TAGS)

function num(obj: Record<string, unknown>, key: string, fallback = 0): number {
  if (!(key in obj) || obj[key] === undefined || obj[key] === null) return fallback
  return parseNumberScalar(obj[key])
}

function str(obj: Record<string, unknown>, key: string, fallback = ''): string {
  const v = obj[key]
  if (v === undefined || v === null) return fallback
  return String(v)
}

function parseAction(v: number): ConnectionLostAction {
  return v === 0x01 ? 0x01 : 0x02
}

function parseCanInst(v: number): 1 | 2 {
  return v === 2 ? 2 : 1
}

function parsePid(obj: Record<string, unknown>, motorNum: number, loop: 'speed' | 'angle'): PidParams {
  const base = `sdowrite_motor${motorNum}_${loop}_pid_`
  const def = defaultPidParams()
  return {
    kp: num(obj, `${base}kp`, def.kp),
    ki: num(obj, `${base}ki`, def.ki),
    kd: num(obj, `${base}kd`, def.kd),
    max_out: num(obj, `${base}max_out`, def.max_out),
    max_iout: num(obj, `${base}max_iout`, def.max_iout),
  }
}

export interface ImportedTopology {
  settings: TopologySettings
  slaves: SlaveInstance[]
  warnings: string[]
}

export function importConfigYaml(yamlText: string): ImportedTopology {
  const parsed = yaml.load(yamlText, { schema: TASK_EDITOR_SCHEMA })
  if (!parsed || typeof parsed !== 'object' || Array.isArray(parsed)) {
    throw new Error('YAML 根节点必须是一个对象（包含 slaves 列表）')
  }

  const root = parsed as Record<string, unknown>
  const warnings: string[] = []

  const settings: TopologySettings = {
    interfaceName: str(root, 'interface', 'enp2s0'),
    cycleUs: num(root, 'cycle_us', 1000) || 1000,
    watchdogTimeoutMs: num(root, 'watchdog_timeout_ms', 20) || 20,
    rtCpu: root.rt_cpu !== undefined && root.rt_cpu !== null ? num(root, 'rt_cpu', 2) : null,
  }

  const slavesRaw = root.slaves
  const slaves: SlaveInstance[] = []

  if (!Array.isArray(slavesRaw)) {
    if (slavesRaw !== undefined && slavesRaw !== null) {
      throw new Error("'slaves' 必须是 YAML 列表")
    }
    return { settings, slaves, warnings }
  }

  slavesRaw.forEach((slaveEntry, sIdx) => {
    if (!slaveEntry || typeof slaveEntry !== 'object' || Array.isArray(slaveEntry)) {
      warnings.push(`跳过无效的 slaves[${sIdx}] 条目`)
      return
    }
    for (const [snKey, slaveBody] of Object.entries(slaveEntry as Record<string, unknown>)) {
      if (!snKey.startsWith('sn')) {
        warnings.push(`忽略非 sn 前缀键: ${snKey}`)
        continue
      }
      const snDigits = snKey.slice(2)
      const body = (slaveBody ?? {}) as Record<string, unknown>
      const modRaw = num(body, 'module_type', 0x03)
      let moduleType: ModuleTypeCode =
        modRaw === 0x04 ? 0x04 : modRaw === 0x05 ? 0x05 : 0x03

      const latencyPubTopic = str(body, 'latency_pub_topic', `/ecat/sn${snDigits}/latency`)
      const tasksRaw = Array.isArray(body.tasks) ? body.tasks : []
      const tasks: TaskInstance[] = []

      tasksRaw.forEach((taskItem, tIdx) => {
        if (!taskItem || typeof taskItem !== 'object' || Array.isArray(taskItem)) return
        for (const [, appBodyRaw] of Object.entries(taskItem as Record<string, unknown>)) {
          const f = (appBodyRaw ?? {}) as Record<string, unknown>
          const typeRaw = num(f, 'sdowrite_task_type', 0) as TaskTypeId
          if (!Object.values(TaskTypeId).includes(typeRaw)) {
            warnings.push(`sn${snDigits} task[${tIdx}]: 不支持的任务类型 ${typeRaw}，已跳过`)
            continue
          }

          const task = createDefaultTask(typeRaw, snDigits, tasks.length + 1)
          task.connectionLostReadAction = parseAction(num(f, 'conf_connection_lost_read_action', 0x02))
          task.connectionLostWriteAction = parseAction(
            num(f, 'sdowrite_connection_lost_write_action', 0x02),
          )
          if ('pub_topic' in f) task.pubTopic = str(f, 'pub_topic', task.pubTopic)
          if ('sub_topic' in f) task.subTopic = str(f, 'sub_topic', task.subTopic)

          switch (typeRaw) {
            case TaskTypeId.HipnucImuCan: {
              const t = task as HipnucImuTask
              t.canInst = parseCanInst(num(f, 'sdowrite_can_inst', 1))
              t.packet1Id = num(f, 'sdowrite_packet1_id', 0x181)
              t.packet2Id = num(f, 'sdowrite_packet2_id', 0x281)
              t.packet3Id = num(f, 'sdowrite_packet3_id', 0x381)
              t.frameName = str(f, 'conf_frame_name', 'imu_link')
              break
            }
            case TaskTypeId.Ms5837: {
              const t = task as Ms5837Task
              t.i2cId = num(f, 'sdowrite_i2c_id', 3)
              const osr = num(f, 'sdowrite_osr_id', 5)
              t.osrId = (osr >= 1 && osr <= 6 ? osr : 5) as 1 | 2 | 3 | 4 | 5 | 6
              break
            }
            case TaskTypeId.SuperCap: {
              const t = task as SuperCapTask
              t.canInst = parseCanInst(num(f, 'sdowrite_can_inst', 1))
              t.chassisToCapId = num(f, 'sdowrite_chassis_to_cap_id', 0x210)
              t.capToChassisId = num(f, 'sdowrite_cap_to_chassis_id', 0x211)
              break
            }
            case TaskTypeId.DjiMotor: {
              const t = task as DjiMotorTask
              t.controlPeriod = num(f, 'sdowrite_control_period', 1)
              t.canPacketId = num(f, 'sdowrite_can_packet_id', 0x200)
              t.canInst = parseCanInst(num(f, 'sdowrite_can_inst', 1))
              for (let m = 1; m <= 4; m++) {
                const cid = num(f, `sdowrite_motor${m}_can_id`, 0)
                const slot = t.motors[m - 1]
                slot.enabled = cid > 0
                slot.can_id = cid > 0 ? cid : 0x200 + m
                if (cid > 0) {
                  const ct = num(f, `sdowrite_motor${m}_control_type`, 1)
                  slot.control_type = (ct === 2 || ct === 3 ? ct : 1) as 1 | 2 | 3
                  if (ct === 2 || ct === 3) slot.speed_pid = parsePid(f, m, 'speed')
                  if (ct === 3) slot.angle_pid = parsePid(f, m, 'angle')
                }
              }
              break
            }
            case TaskTypeId.DmMotor: {
              const t = task as DmMotorTask
              t.controlPeriod = num(f, 'sdowrite_control_period', 1)
              t.canId = num(f, 'sdowrite_can_id', 0x01)
              t.masterId = num(f, 'sdowrite_master_id', 0x11)
              t.canInst = parseCanInst(num(f, 'sdowrite_can_inst', 1))
              const ct = num(f, 'sdowrite_control_type', 1)
              t.controlType = (ct === 2 || ct === 3 ? ct : 1) as 1 | 2 | 3
              t.pMax = num(f, 'conf_pmax', 12.5)
              t.vMax = num(f, 'conf_vmax', 30.0)
              t.tMax = num(f, 'conf_tmax', 10.0)
              break
            }
            case TaskTypeId.LkMotor: {
              const t = task as LkMotorTask
              t.controlPeriod = num(f, 'sdowrite_control_period', 1)
              t.canInst = parseCanInst(num(f, 'sdowrite_can_inst', 1))
              const ct = num(f, 'sdowrite_control_type', 1)
              t.controlType = (ct >= 1 && ct <= 8 ? ct : 1) as 1 | 2 | 3 | 4 | 5 | 6 | 7 | 8
              if (ct !== 8) {
                t.canPacketId = num(f, 'sdowrite_can_packet_id', 0x141)
              }
              break
            }
            case TaskTypeId.DdMotor: {
              const t = task as DdMotorTask
              t.canBaudrate = num(f, 'sdowrite_can_baudrate', 1)
              t.controlPeriod = num(f, 'sdowrite_control_period', 1)
              t.canPacketId = num(f, 'sdowrite_can_packet_id', 0x32)
              t.canInst = parseCanInst(num(f, 'sdowrite_can_inst', 1))
              for (let m = 1; m <= 4; m++) {
                const cid = num(f, `sdowrite_motor${m}_can_id`, 0)
                const slot = t.motors[m - 1]
                slot.enabled = cid > 0
                slot.can_id = cid > 0 ? cid : 0x96 + m
                if (cid > 0) {
                  slot.control_type = num(f, `sdowrite_motor${m}_control_type`, 1)
                }
              }
              break
            }
            case TaskTypeId.Dshot: {
              const t = task as DshotTask
              t.dshotId = num(f, 'sdowrite_dshot_id', 1)
              t.initValue = num(f, 'sdowrite_init_value', 0)
              break
            }
            case TaskTypeId.OnBoardPwm: {
              const t = task as OnBoardPwmTask
              t.portId = num(f, 'sdowrite_port_id', 1)
              t.pwmPeriod = num(f, 'sdowrite_pwm_period', 20000)
              t.initValue = num(f, 'sdowrite_init_value', 1500)
              break
            }
            case TaskTypeId.ExternalPwm: {
              const t = task as ExternalPwmTask
              t.uartId = num(f, 'sdowrite_uart_id', 1)
              t.pwmPeriod = num(f, 'sdowrite_pwm_period', 20000)
              t.channelNum = num(f, 'sdowrite_channel_num', 4)
              t.initValue = num(f, 'sdowrite_init_value', 1500)
              break
            }
            default:
              break
          }

          tasks.push(task)
        }
      })

      // Auto-upgrade to Large PDO if official YAML omitted module_type and TxPDO > 80
      if (!('module_type' in body)) {
        const estimatedTx = tasks.reduce((acc, tk) => {
          if (tk.typeId === TaskTypeId.LkMotor && tk.controlType === 8) return acc + 32
          if (tk.typeId === TaskTypeId.HipnucImuCan) return acc + 21
          if (tk.typeId === TaskTypeId.SbusRc) return acc + 24
          if (tk.typeId === TaskTypeId.DjiRc) return acc + 19
          if (tk.typeId === TaskTypeId.Vt13Rc) return acc + 18
          if (tk.typeId === TaskTypeId.DjiMotor || tk.typeId === TaskTypeId.DdMotor) {
            return acc + tk.motors.filter((m) => m.enabled).length * 9
          }
          if (tk.typeId === TaskTypeId.DmMotor || tk.typeId === TaskTypeId.Ms5837) return acc + 9
          if (tk.typeId === TaskTypeId.LkMotor) return acc + 8
          if (tk.typeId === TaskTypeId.SuperCap || tk.typeId === TaskTypeId.CanPmu) return acc + 7
          return acc
        }, 0)
        if (estimatedTx > 80) {
          moduleType = 0x04
          warnings.push(`sn${snDigits} 未指定 module_type 但 TxPDO 需求 ${estimatedTx}B > 80B，已自动识别为 H750 Large PDO V.`)
        }
      }

      slaves.push({
        id: generateUid('slave'),
        moduleType,
        sn: snDigits,
        latencyPubTopic,
        tasks,
      })
    }
  })

  return { settings, slaves, warnings }
}
