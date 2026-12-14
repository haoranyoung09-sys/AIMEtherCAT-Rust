import { MODULE_SPECS, TASK_CATALOG } from './catalog'
import {
  type CompiledSlaveResult,
  type CompiledTaskInfo,
  type CompiledTopologyResult,
  type DiagnosticItem,
  type ExportMode,
  type PdoSlice,
  type PidParams,
  type SlaveInstance,
  type TaskInstance,
  TaskTypeId,
  type TopologySettings,
} from './types'

export class LittleEndianWriter {
  private bytes: number[] = []
  private scratch = new ArrayBuffer(4)
  private view = new DataView(this.scratch)

  writeU8(v: number): void {
    this.bytes.push(v & 0xff)
  }

  writeU16(v: number): void {
    this.view.setUint16(0, v >>> 0, true)
    this.bytes.push(this.view.getUint8(0), this.view.getUint8(1))
  }

  writeU32(v: number): void {
    this.view.setUint32(0, v >>> 0, true)
    this.bytes.push(
      this.view.getUint8(0),
      this.view.getUint8(1),
      this.view.getUint8(2),
      this.view.getUint8(3),
    )
  }

  writeF32(v: number): void {
    this.view.setFloat32(0, Number.isFinite(v) ? v : 0, true)
    this.bytes.push(
      this.view.getUint8(0),
      this.view.getUint8(1),
      this.view.getUint8(2),
      this.view.getUint8(3),
    )
  }

  length(): number {
    return this.bytes.length
  }

  toUint8Array(): Uint8Array {
    return new Uint8Array(this.bytes)
  }
}

export function getTaskPdoSizes(task: TaskInstance): { readLen: number; writeLen: number } {
  switch (task.typeId) {
    case TaskTypeId.DjiRc:
      return { readLen: 19, writeLen: 0 }
    case TaskTypeId.SbusRc:
      return { readLen: 24, writeLen: 0 }
    case TaskTypeId.Vt13Rc:
      return { readLen: 18, writeLen: 0 }
    case TaskTypeId.CanPmu:
      return { readLen: 7, writeLen: 0 }
    case TaskTypeId.HipnucImuCan:
      return { readLen: 21, writeLen: 0 }
    case TaskTypeId.Ms5837:
      return { readLen: 9, writeLen: 0 }
    case TaskTypeId.SuperCap:
      return { readLen: 7, writeLen: 4 }
    case TaskTypeId.DjiMotor: {
      const enabledCount = task.motors.filter((m) => m.enabled && m.can_id > 0).length
      return { readLen: enabledCount * 9, writeLen: enabledCount * 3 }
    }
    case TaskTypeId.DmMotor:
      return { readLen: 9, writeLen: task.controlType === 3 ? 5 : 9 }
    case TaskTypeId.LkMotor: {
      const readLen = task.controlType === 8 ? 32 : 8
      let writeLen = 3
      switch (task.controlType) {
        case 1:
        case 2:
          writeLen = 3
          break
        case 3:
        case 5:
          writeLen = 7
          break
        case 4:
          writeLen = 5
          break
        case 6:
          writeLen = 6
          break
        case 7:
        case 8:
          writeLen = 8
          break
      }
      return { readLen, writeLen }
    }
    case TaskTypeId.DdMotor: {
      const enabledCount = task.motors.filter((m) => m.enabled && m.can_id > 0).length
      return { readLen: enabledCount * 9, writeLen: enabledCount * 3 }
    }
    case TaskTypeId.Dshot:
      return { readLen: 0, writeLen: 8 }
    case TaskTypeId.OnBoardPwm:
      return { readLen: 0, writeLen: 8 }
    case TaskTypeId.ExternalPwm:
      return { readLen: 0, writeLen: Math.max(0, Math.min(16, Math.floor(task.channelNum))) * 2 }
  }
}

function encodePid(w: LittleEndianWriter, pid: PidParams): void {
  w.writeF32(pid.kp)
  w.writeF32(pid.ki)
  w.writeF32(pid.kd)
  w.writeF32(pid.max_out)
  w.writeF32(pid.max_iout)
}

export function encodeTaskSdoEntry(task: TaskInstance, w: LittleEndianWriter): void {
  w.writeU8(task.typeId)
  switch (task.typeId) {
    case TaskTypeId.DjiRc:
    case TaskTypeId.CanPmu:
    case TaskTypeId.SbusRc:
    case TaskTypeId.Vt13Rc:
      break
    case TaskTypeId.LkMotor:
      w.writeU8(task.connectionLostWriteAction)
      w.writeU16(task.controlPeriod)
      w.writeU8(task.controlType)
      if (task.controlType !== 8) {
        w.writeU32(task.canPacketId)
      }
      w.writeU8(task.canInst)
      break
    case TaskTypeId.HipnucImuCan:
      w.writeU8(task.canInst)
      w.writeU32(task.packet1Id)
      w.writeU32(task.packet2Id)
      w.writeU32(task.packet3Id)
      break
    case TaskTypeId.Dshot:
      w.writeU8(task.connectionLostWriteAction)
      w.writeU8(task.dshotId)
      w.writeU16(task.initValue)
      break
    case TaskTypeId.DjiMotor:
      w.writeU8(task.connectionLostWriteAction)
      w.writeU16(task.controlPeriod)
      w.writeU32(task.canPacketId)
      for (const m of task.motors) {
        w.writeU32(m.enabled ? m.can_id : 0)
      }
      w.writeU8(task.canInst)
      for (const m of task.motors) {
        if (!m.enabled || m.can_id === 0) continue
        w.writeU8(m.control_type)
        if (m.control_type === 2 || m.control_type === 3) {
          encodePid(w, m.speed_pid)
        }
        if (m.control_type === 3) {
          encodePid(w, m.angle_pid)
        }
      }
      break
    case TaskTypeId.OnBoardPwm:
      w.writeU8(task.connectionLostWriteAction)
      w.writeU8(task.portId)
      w.writeU16(task.pwmPeriod)
      w.writeU16(task.initValue)
      break
    case TaskTypeId.ExternalPwm:
      w.writeU8(task.connectionLostWriteAction)
      w.writeU8(task.uartId)
      w.writeU16(task.pwmPeriod)
      w.writeU8(task.channelNum)
      w.writeU16(task.initValue)
      break
    case TaskTypeId.Ms5837:
      w.writeU8(task.i2cId)
      w.writeU8(task.osrId)
      break
    case TaskTypeId.DmMotor:
      w.writeU8(task.connectionLostWriteAction)
      w.writeU16(task.controlPeriod)
      w.writeU16(task.canId)
      w.writeU16(task.masterId)
      w.writeU8(task.canInst)
      w.writeU8(task.controlType)
      break
    case TaskTypeId.SuperCap:
      w.writeU8(task.connectionLostWriteAction)
      w.writeU8(task.canInst)
      w.writeU32(task.chassisToCapId)
      w.writeU32(task.capToChassisId)
      break
    case TaskTypeId.DdMotor:
      w.writeU8(task.canBaudrate)
      w.writeU8(task.connectionLostWriteAction)
      w.writeU16(task.controlPeriod)
      w.writeU32(task.canPacketId)
      for (const m of task.motors) {
        w.writeU32(m.enabled ? m.can_id : 0)
      }
      w.writeU8(task.canInst)
      for (const m of task.motors) {
        if (!m.enabled || m.can_id === 0) continue
        w.writeU8(m.control_type)
      }
      break
  }
}

function fmtHex(v: number, minDigits = 2): string {
  const n = Math.max(0, Math.floor(v)) >>> 0
  return `0x${n.toString(16).toUpperCase().padStart(minDigits, '0')}`
}

function fmtFloat(v: number): string {
  const n = Number.isFinite(v) ? v : 0
  const s = String(n)
  return s.includes('.') || s.includes('e') || s.includes('E') ? s : `${s}.0`
}

function escapeYamlSingleQuoted(s: string): string {
  return s.replace(/'/g, "''")
}

function renderTaskYamlLines(
  task: TaskInstance,
  appIndex: number,
  slaveSn: string,
  pdoReadOffset: number,
  pdoWriteOffset: number,
  hasRead: boolean,
  hasWrite: boolean,
): string[] {
  const indent = '            '
  const snClean = slaveSn.trim() || '0'
  const pubTopic = task.pubTopic.trim() || `/ecat/sn${snClean}/app${appIndex}/read`
  const subTopic = task.subTopic.trim() || `/ecat/sn${snClean}/app${appIndex}/write`
  const lines: string[] = [
    `        - app_${appIndex}:`,
    `${indent}sdowrite_task_type: !uint8_t ${task.typeId}`,
  ]

  const meta = TASK_CATALOG[task.typeId]
  if (hasRead || meta.hasRead) {
    lines.push(
      `${indent}conf_connection_lost_read_action: !uint8_t ${fmtHex(task.connectionLostReadAction)}`,
    )
  }
  if (hasWrite || meta.hasWrite) {
    lines.push(
      `${indent}sdowrite_connection_lost_write_action: !uint8_t ${fmtHex(task.connectionLostWriteAction)}`,
    )
  }
  if (hasRead) {
    lines.push(`${indent}pub_topic: !std::string '${escapeYamlSingleQuoted(pubTopic)}'`)
    lines.push(`${indent}pdoread_offset: !uint16_t ${pdoReadOffset}`)
  }
  if (hasWrite) {
    lines.push(`${indent}sub_topic: !std::string '${escapeYamlSingleQuoted(subTopic)}'`)
    lines.push(`${indent}pdowrite_offset: !uint16_t ${pdoWriteOffset}`)
  }

  switch (task.typeId) {
    case TaskTypeId.DjiRc:
    case TaskTypeId.SbusRc:
    case TaskTypeId.Vt13Rc:
    case TaskTypeId.CanPmu:
      break
    case TaskTypeId.HipnucImuCan:
      lines.push(`${indent}sdowrite_can_inst: !uint8_t ${task.canInst}`)
      lines.push(`${indent}sdowrite_packet1_id: !uint32_t ${fmtHex(task.packet1Id, 3)}`)
      lines.push(`${indent}sdowrite_packet2_id: !uint32_t ${fmtHex(task.packet2Id, 3)}`)
      lines.push(`${indent}sdowrite_packet3_id: !uint32_t ${fmtHex(task.packet3Id, 3)}`)
      lines.push(
        `${indent}conf_frame_name: !std::string '${escapeYamlSingleQuoted(task.frameName.trim() || 'imu_link')}'`,
      )
      break
    case TaskTypeId.Ms5837:
      lines.push(`${indent}sdowrite_i2c_id: !uint8_t ${task.i2cId}`)
      lines.push(`${indent}sdowrite_osr_id: !uint8_t ${task.osrId}`)
      break
    case TaskTypeId.SuperCap:
      lines.push(`${indent}sdowrite_can_inst: !uint8_t ${task.canInst}`)
      lines.push(`${indent}sdowrite_chassis_to_cap_id: !uint32_t ${fmtHex(task.chassisToCapId, 3)}`)
      lines.push(`${indent}sdowrite_cap_to_chassis_id: !uint32_t ${fmtHex(task.capToChassisId, 3)}`)
      break
    case TaskTypeId.DjiMotor:
      lines.push(`${indent}sdowrite_control_period: !uint16_t ${task.controlPeriod}`)
      lines.push(`${indent}sdowrite_can_packet_id: !uint32_t ${fmtHex(task.canPacketId, 3)}`)
      task.motors.forEach((m, idx) => {
        const val = m.enabled && m.can_id > 0 ? fmtHex(m.can_id, 3) : '0'
        lines.push(`${indent}sdowrite_motor${idx + 1}_can_id: !uint32_t ${val}`)
      })
      lines.push(`${indent}sdowrite_can_inst: !uint8_t ${task.canInst}`)
      task.motors.forEach((m, idx) => {
        if (!m.enabled || m.can_id === 0) return
        const n = idx + 1
        lines.push(`${indent}sdowrite_motor${n}_control_type: !uint8_t ${m.control_type}`)
        if (m.control_type === 2 || m.control_type === 3) {
          lines.push(`${indent}sdowrite_motor${n}_speed_pid_kp: !float ${fmtFloat(m.speed_pid.kp)}`)
          lines.push(`${indent}sdowrite_motor${n}_speed_pid_ki: !float ${fmtFloat(m.speed_pid.ki)}`)
          lines.push(`${indent}sdowrite_motor${n}_speed_pid_kd: !float ${fmtFloat(m.speed_pid.kd)}`)
          lines.push(
            `${indent}sdowrite_motor${n}_speed_pid_max_out: !float ${fmtFloat(m.speed_pid.max_out)}`,
          )
          lines.push(
            `${indent}sdowrite_motor${n}_speed_pid_max_iout: !float ${fmtFloat(m.speed_pid.max_iout)}`,
          )
        }
        if (m.control_type === 3) {
          lines.push(`${indent}sdowrite_motor${n}_angle_pid_kp: !float ${fmtFloat(m.angle_pid.kp)}`)
          lines.push(`${indent}sdowrite_motor${n}_angle_pid_ki: !float ${fmtFloat(m.angle_pid.ki)}`)
          lines.push(`${indent}sdowrite_motor${n}_angle_pid_kd: !float ${fmtFloat(m.angle_pid.kd)}`)
          lines.push(
            `${indent}sdowrite_motor${n}_angle_pid_max_out: !float ${fmtFloat(m.angle_pid.max_out)}`,
          )
          lines.push(
            `${indent}sdowrite_motor${n}_angle_pid_max_iout: !float ${fmtFloat(m.angle_pid.max_iout)}`,
          )
        }
      })
      break
    case TaskTypeId.DmMotor:
      lines.push(`${indent}sdowrite_control_period: !uint16_t ${task.controlPeriod}`)
      lines.push(`${indent}sdowrite_can_id: !uint16_t ${fmtHex(task.canId, 2)}`)
      lines.push(`${indent}sdowrite_master_id: !uint16_t ${fmtHex(task.masterId, 2)}`)
      lines.push(`${indent}sdowrite_can_inst: !uint8_t ${task.canInst}`)
      lines.push(`${indent}sdowrite_control_type: !uint8_t ${task.controlType}`)
      lines.push(`${indent}conf_pmax: !float ${fmtFloat(task.pMax)}`)
      lines.push(`${indent}conf_vmax: !float ${fmtFloat(task.vMax)}`)
      lines.push(`${indent}conf_tmax: !float ${fmtFloat(task.tMax)}`)
      break
    case TaskTypeId.LkMotor:
      lines.push(`${indent}sdowrite_control_period: !uint16_t ${task.controlPeriod}`)
      lines.push(`${indent}sdowrite_can_inst: !uint8_t ${task.canInst}`)
      lines.push(`${indent}sdowrite_control_type: !uint8_t ${fmtHex(task.controlType)}`)
      if (task.controlType !== 8) {
        lines.push(`${indent}sdowrite_can_packet_id: !uint32_t ${fmtHex(task.canPacketId, 3)}`)
      }
      break
    case TaskTypeId.DdMotor:
      lines.push(`${indent}sdowrite_can_baudrate: !uint8_t ${task.canBaudrate}`)
      lines.push(`${indent}sdowrite_control_period: !uint16_t ${task.controlPeriod}`)
      lines.push(`${indent}sdowrite_can_packet_id: !uint32_t ${fmtHex(task.canPacketId, 2)}`)
      task.motors.forEach((m, idx) => {
        const val = m.enabled && m.can_id > 0 ? fmtHex(m.can_id, 2) : '0'
        lines.push(`${indent}sdowrite_motor${idx + 1}_can_id: !uint32_t ${val}`)
      })
      lines.push(`${indent}sdowrite_can_inst: !uint8_t ${task.canInst}`)
      task.motors.forEach((m, idx) => {
        if (!m.enabled || m.can_id === 0) return
        lines.push(`${indent}sdowrite_motor${idx + 1}_control_type: !uint8_t ${m.control_type}`)
      })
      break
    case TaskTypeId.Dshot:
      lines.push(`${indent}sdowrite_dshot_id: !uint8_t ${task.dshotId}`)
      lines.push(`${indent}sdowrite_init_value: !uint16_t ${task.initValue}`)
      break
    case TaskTypeId.OnBoardPwm:
      lines.push(`${indent}sdowrite_port_id: !uint8_t ${task.portId}`)
      lines.push(`${indent}sdowrite_pwm_period: !uint16_t ${task.pwmPeriod}`)
      lines.push(`${indent}sdowrite_init_value: !uint16_t ${task.initValue}`)
      break
    case TaskTypeId.ExternalPwm:
      lines.push(`${indent}sdowrite_uart_id: !uint8_t ${task.uartId}`)
      lines.push(`${indent}sdowrite_pwm_period: !uint16_t ${task.pwmPeriod}`)
      lines.push(`${indent}sdowrite_channel_num: !uint8_t ${task.channelNum}`)
      lines.push(`${indent}sdowrite_init_value: !uint16_t ${task.initValue}`)
      break
  }

  return lines
}

function collectSlaveDiagnostics(
  slave: SlaveInstance,
  txPdoUsed: number,
  rxPdoUsed: number,
): DiagnosticItem[] {
  const spec = MODULE_SPECS[slave.moduleType]
  const diags: DiagnosticItem[] = []
  const snStr = slave.sn.trim()

  if (!/^\d+$/.test(snStr)) {
    diags.push({
      level: 'error',
      slaveId: slave.id,
      slaveSn: snStr || '(空)',
      message: `Slave SN 必须为 32 位无符号十进制整数（当前: "${snStr}"）`,
    })
  } else {
    const snNum = Number(snStr)
    if (!Number.isSafeInteger(snNum) || snNum < 0 || snNum > 0xffffffff) {
      diags.push({
        level: 'error',
        slaveId: slave.id,
        slaveSn: snStr,
        message: `Slave SN 超出 u32 范围 (0..4294967295)`,
      })
    }
  }

  if (slave.tasks.length === 0) {
    diags.push({
      level: 'error',
      slaveId: slave.id,
      slaveSn: snStr,
      message: '从站至少需要配置 1 个任务，否则主站校验会失败',
    })
  } else if (slave.tasks.length > 255) {
    diags.push({
      level: 'error',
      slaveId: slave.id,
      slaveSn: snStr,
      message: `任务数量 ${slave.tasks.length} 超过协议上限 (255)`,
    })
  }

  if (txPdoUsed > spec.txPdoLimit) {
    diags.push({
      level: 'error',
      slaveId: slave.id,
      slaveSn: snStr,
      message: `TxPDO 字节溢出：${txPdoUsed} B > ${spec.txPdoLimit} B（建议切换为 Large PDO V. 或精简任务）`,
    })
  }
  if (rxPdoUsed > spec.rxPdoLimit) {
    diags.push({
      level: 'error',
      slaveId: slave.id,
      slaveSn: snStr,
      message: `RxPDO 字节溢出：${rxPdoUsed} B > ${spec.rxPdoLimit} B`,
    })
  }

  // Track CAN IDs per bus & single-instance hardware peripherals
  const canUsage = new Map<string, { appName: string; role: string }>()
  const peripheralUsage = new Map<string, string>()

  const claimCanId = (bus: number, id: number, appName: string, taskId: string, role: string) => {
    if (id <= 0) return
    const key = `CAN${bus}:${fmtHex(id, 3)}`
    const prev = canUsage.get(key)
    if (prev) {
      diags.push({
        level: 'warning',
        slaveId: slave.id,
        slaveSn: snStr,
        taskId,
        appName,
        message: `CAN ID 冲突：${key} 同时被 ${prev.appName}(${prev.role}) 与 ${appName}(${role}) 使用`,
      })
    } else {
      canUsage.set(key, { appName, role })
    }
  }

  const claimPeripheral = (key: string, label: string, appName: string, taskId: string) => {
    const prev = peripheralUsage.get(key)
    if (prev) {
      diags.push({
        level: 'warning',
        slaveId: slave.id,
        slaveSn: snStr,
        taskId,
        appName,
        message: `外设冲突：${label} 同时被 ${prev} 与 ${appName} 占用`,
      })
    } else {
      peripheralUsage.set(key, appName)
    }
  }

  slave.tasks.forEach((task, idx) => {
    const appName = `app_${idx + 1}`

    if (spec.allowedTaskTypes && !spec.allowedTaskTypes.includes(task.typeId)) {
      diags.push({
        level: 'error',
        slaveId: slave.id,
        slaveSn: snStr,
        taskId: task.id,
        appName,
        message: `${spec.name} 当前固件不支持 ${TASK_CATALOG[task.typeId].name}`,
      })
    }

    if (spec.forcedCanInst) {
      if (
        'canInst' in task &&
        typeof task.canInst === 'number' &&
        task.canInst !== spec.forcedCanInst
      ) {
        diags.push({
          level: 'error',
          slaveId: slave.id,
          slaveSn: snStr,
          taskId: task.id,
          appName,
          message: `${spec.name} 仅支持 CAN${spec.forcedCanInst}，当前配置为 CAN${task.canInst}`,
        })
      }
    }

    switch (task.typeId) {
      case TaskTypeId.DjiRc:
      case TaskTypeId.SbusRc:
      case TaskTypeId.Vt13Rc:
        claimPeripheral('rc_uart', '板载遥控器串口 (DBUS/SBUS/VT13)', appName, task.id)
        break
      case TaskTypeId.DjiMotor: {
        const enabled = task.motors.filter((m) => m.enabled && m.can_id > 0)
        if (enabled.length === 0) {
          diags.push({
            level: 'warning',
            slaveId: slave.id,
            slaveSn: snStr,
            taskId: task.id,
            appName,
            message: 'DJI Motor 未启用任何电机槽位（PDO 长度为 0）',
          })
        }
        claimCanId(task.canInst, task.canPacketId, appName, task.id, 'DJI 控制帧')
        task.motors.forEach((m, mi) => {
          if (m.enabled && m.can_id > 0) {
            claimCanId(task.canInst, m.can_id, appName, task.id, `DJI Motor${mi + 1} 反馈`)
          }
        })
        break
      }
      case TaskTypeId.DdMotor: {
        const enabled = task.motors.filter((m) => m.enabled && m.can_id > 0)
        if (enabled.length === 0) {
          diags.push({
            level: 'warning',
            slaveId: slave.id,
            slaveSn: snStr,
            taskId: task.id,
            appName,
            message: 'DD Motor 未启用任何电机槽位（PDO 长度为 0）',
          })
        }
        claimCanId(task.canInst, task.canPacketId, appName, task.id, 'DD 控制帧')
        task.motors.forEach((m, mi) => {
          if (m.enabled && m.can_id > 0) {
            claimCanId(task.canInst, m.can_id, appName, task.id, `DD Motor${mi + 1} 反馈`)
          }
        })
        break
      }
      case TaskTypeId.DmMotor:
        if (
          !Number.isFinite(task.pMax) ||
          task.pMax <= 0 ||
          !Number.isFinite(task.vMax) ||
          task.vMax <= 0 ||
          !Number.isFinite(task.tMax) ||
          task.tMax <= 0
        ) {
          diags.push({
            level: 'error',
            slaveId: slave.id,
            slaveSn: snStr,
            taskId: task.id,
            appName,
            message: 'DM Motor 量程参数 (pMax / vMax / tMax) 必须为正数',
          })
        }
        claimCanId(task.canInst, task.canId, appName, task.id, 'DM 控制 ID')
        claimCanId(task.canInst, task.masterId, appName, task.id, 'DM Master 反馈 ID')
        break
      case TaskTypeId.LkMotor:
        if (task.controlType !== 8) {
          claimCanId(task.canInst, task.canPacketId, appName, task.id, 'LK 单机 CAN ID')
        } else {
          claimCanId(task.canInst, 0x280, appName, task.id, 'LK 广播控制帧 0x280')
        }
        break
      case TaskTypeId.HipnucImuCan:
        claimCanId(task.canInst, task.packet1Id, appName, task.id, 'IMU Packet1')
        claimCanId(task.canInst, task.packet2Id, appName, task.id, 'IMU Packet2')
        claimCanId(task.canInst, task.packet3Id, appName, task.id, 'IMU Packet3')
        break
      case TaskTypeId.SuperCap:
        claimCanId(task.canInst, task.chassisToCapId, appName, task.id, 'SuperCap 下行')
        claimCanId(task.canInst, task.capToChassisId, appName, task.id, 'SuperCap 上行')
        break
      case TaskTypeId.Dshot:
        claimPeripheral(`tim_port_${task.dshotId}`, `TIM Port${task.dshotId} (DSHOT/PWM)`, appName, task.id)
        break
      case TaskTypeId.OnBoardPwm:
        claimPeripheral(`tim_port_${task.portId}`, `TIM Port${task.portId} (DSHOT/PWM)`, appName, task.id)
        break
      case TaskTypeId.ExternalPwm:
        claimPeripheral(`uart_${task.uartId}`, `UART${task.uartId}`, appName, task.id)
        if (task.channelNum < 1 || task.channelNum > 16) {
          diags.push({
            level: 'error',
            slaveId: slave.id,
            slaveSn: snStr,
            taskId: task.id,
            appName,
            message: `External PWM 通道数需在 1..16 之间（当前: ${task.channelNum}）`,
          })
        }
        break
      case TaskTypeId.Ms5837:
        claimPeripheral(`i2c_${task.i2cId}`, `I2C${task.i2cId}`, appName, task.id)
        break
      case TaskTypeId.CanPmu:
        break
    }
  })

  return diags
}

export function compileSlave(
  slave: SlaveInstance,
  slaveIndex: number,
  exportMode: ExportMode,
): CompiledSlaveResult {
  const spec = MODULE_SPECS[slave.moduleType]
  const writer = new LittleEndianWriter()
  writer.writeU8(slave.tasks.length)

  let txCursor = 0
  let rxCursor = 0
  const txSlices: PdoSlice[] = []
  const rxSlices: PdoSlice[] = []
  const compiledTasks: CompiledTaskInfo[] = []
  const taskYamlBlocks: string[] = []

  slave.tasks.forEach((task, idx) => {
    const appIndex = idx + 1
    const appName = `app_${appIndex}`
    const meta = TASK_CATALOG[task.typeId]
    const { readLen, writeLen } = getTaskPdoSizes(task)
    const pdoReadOffset = txCursor
    const pdoWriteOffset = rxCursor

    if (readLen > 0) {
      txSlices.push({
        taskId: task.id,
        appIndex,
        appName,
        taskType: task.typeId,
        taskName: meta.shortLabel,
        color: meta.color,
        offset: pdoReadOffset,
        length: readLen,
      })
      txCursor += readLen
    }
    if (writeLen > 0) {
      rxSlices.push({
        taskId: task.id,
        appIndex,
        appName,
        taskType: task.typeId,
        taskName: meta.shortLabel,
        color: meta.color,
        offset: pdoWriteOffset,
        length: writeLen,
      })
      rxCursor += writeLen
    }

    const beforeSdo = writer.length()
    encodeTaskSdoEntry(task, writer)
    const sdoBytesLen = writer.length() - beforeSdo

    compiledTasks.push({
      taskId: task.id,
      appIndex,
      appName,
      typeId: task.typeId,
      pdoReadOffset,
      pdoReadLen: readLen,
      pdoWriteOffset,
      pdoWriteLen: writeLen,
      sdoOffset: beforeSdo,
      sdoBytesLen,
    })

    const hasRead = readLen > 0
    const hasWrite = writeLen > 0
    taskYamlBlocks.push(
      renderTaskYamlLines(
        task,
        appIndex,
        slave.sn,
        pdoReadOffset,
        pdoWriteOffset,
        hasRead,
        hasWrite,
      ).join('\n'),
    )
  })

  const argBuf = writer.toUint8Array()
  const sdoLen = argBuf.length
  const snClean = slave.sn.trim() || '0'
  const latencyTopic = slave.latencyPubTopic.trim() || `/ecat/sn${snClean}/latency`

  const slaveLines: string[] = [`  - sn${snClean}:`]
  if (exportMode === 'rust-full') {
    slaveLines.push(`      module_type: !uint32_t ${fmtHex(slave.moduleType, 2)}`)
  }
  slaveLines.push(`      sdo_len: !uint16_t ${sdoLen}`)
  slaveLines.push(`      task_count: !uint8_t ${slave.tasks.length}`)
  slaveLines.push(`      latency_pub_topic: !std::string '${escapeYamlSingleQuoted(latencyTopic)}'`)
  slaveLines.push('')
  slaveLines.push('      tasks:')
  if (taskYamlBlocks.length > 0) {
    slaveLines.push(taskYamlBlocks.join('\n\n'))
  }

  const diagnostics = collectSlaveDiagnostics(slave, txCursor, rxCursor)

  return {
    slaveId: slave.id,
    slaveIndex,
    sn: snClean,
    moduleSpec: spec,
    sdoLen,
    taskCount: slave.tasks.length,
    txPdoUsed: txCursor,
    rxPdoUsed: rxCursor,
    txOverflow: txCursor > spec.txPdoLimit,
    rxOverflow: rxCursor > spec.rxPdoLimit,
    txSlices,
    rxSlices,
    tasks: compiledTasks,
    argBuf,
    yamlSnippet: slaveLines.join('\n'),
    diagnostics,
  }
}

export function compileTopology(
  settings: TopologySettings,
  slaves: SlaveInstance[],
  exportMode: ExportMode,
): CompiledTopologyResult {
  const compiledSlaves = slaves.map((s, idx) => compileSlave(s, idx, exportMode))
  const diagnostics: DiagnosticItem[] = []

  // Duplicate SN detection
  const seenSn = new Map<string, number>()
  compiledSlaves.forEach((cs) => {
    if (seenSn.has(cs.sn)) {
      diagnostics.push({
        level: 'error',
        slaveId: cs.slaveId,
        slaveSn: cs.sn,
        message: `重复的从站序列号 sn${cs.sn}（与 Slave ${seenSn.get(cs.sn)! + 1} 冲突）`,
      })
    } else {
      seenSn.set(cs.sn, cs.slaveIndex)
    }
    diagnostics.push(...cs.diagnostics)
  })

  const headerLines: string[] = []
  if (exportMode === 'rust-full') {
    headerLines.push('# Generated by AIMEtherCAT-Rust TaskEditor')
    headerLines.push(`interface: ${settings.interfaceName.trim() || 'enp2s0'}`)
    headerLines.push(`cycle_us: ${Math.max(100, Math.floor(settings.cycleUs || 1000))}`)
    headerLines.push(
      `watchdog_timeout_ms: ${Math.max(1, Math.floor(settings.watchdogTimeoutMs || 20))}`,
    )
    if (settings.rtCpu !== null && Number.isInteger(settings.rtCpu) && settings.rtCpu >= 0) {
      headerLines.push(`rt_cpu: ${settings.rtCpu}`)
    }
    headerLines.push('')
  }
  headerLines.push('slaves:')

  const body = compiledSlaves.map((s) => s.yamlSnippet).join('\n\n')
  const fullYaml = body ? `${headerLines.join('\n')}\n${body}\n` : `${headerLines.join('\n')}\n`

  return {
    fullYaml,
    slaves: compiledSlaves,
    diagnostics,
    hasErrors: diagnostics.some((d) => d.level === 'error'),
    hasWarnings: diagnostics.some((d) => d.level === 'warning'),
  }
}

export function formatHexDump(bytes: Uint8Array): string {
  const lines: string[] = []
  for (let offset = 0; offset < bytes.length; offset += 16) {
    const chunk = bytes.slice(offset, offset + 16)
    const hex = Array.from(chunk)
      .map((b) => b.toString(16).toUpperCase().padStart(2, '0'))
      .join(' ')
    lines.push(`${offset.toString(16).toUpperCase().padStart(4, '0')}  ${hex}`)
  }
  return lines.join('\n')
}
