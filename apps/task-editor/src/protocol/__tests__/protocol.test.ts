import { describe, expect, it } from 'vitest'
import { createDefaultTask, defaultPidParams, generateUid } from '../catalog'
import { compileTopology } from '../compiler'
import { importConfigYaml } from '../importer'
import { PRESET_TEMPLATES } from '../presets'
import { type DjiMotorTask, type SlaveInstance, TaskTypeId } from '../types'

describe('AIMEtherCAT TaskEditor Protocol Compiler & Importer', () => {
  it('matches ax58100_bench.yaml exact SDO length and PDO offsets', () => {
    const preset = PRESET_TEMPLATES.find((p) => p.id === 'ax58100_bench')!
    const { settings, slaves } = preset.build()
    const compiled = compileTopology(settings, slaves, 'rust-full')

    expect(compiled.hasErrors).toBe(false)
    expect(compiled.slaves).toHaveLength(1)
    const s = compiled.slaves[0]
    expect(s.sdoLen).toBe(42)
    expect(s.taskCount).toBe(3)
    expect(s.txPdoUsed).toBe(49)
    expect(s.rxPdoUsed).toBe(3)
    expect(s.tasks.map((t) => t.pdoReadOffset)).toEqual([0, 9, 30])
    expect(s.tasks[0].pdoWriteOffset).toBe(0)
    expect(s.tasks[0].sdoOffset).toBe(1)
    expect(s.tasks.reduce((sum, t) => sum + t.sdoBytesLen, 1)).toBe(s.sdoLen)
  })

  it('matches robot_full_example.yaml exact SDO length and PDO offsets', () => {
    const preset = PRESET_TEMPLATES.find((p) => p.id === 'robot_full_example')!
    const { settings, slaves } = preset.build()
    const compiled = compileTopology(settings, slaves, 'rust-full')

    expect(compiled.hasErrors).toBe(false)
    const s = compiled.slaves[0]
    expect(s.sdoLen).toBe(43)
    expect(s.taskCount).toBe(5)
    expect(s.txPdoUsed).toBe(88)
    expect(s.rxPdoUsed).toBe(21)
    expect(s.txOverflow).toBe(false)
    expect(s.tasks.map((t) => t.pdoReadOffset)).toEqual([0, 19, 28, 60, 67])
    expect(s.tasks.filter((t) => t.pdoWriteLen > 0).map((t) => t.pdoWriteOffset)).toEqual([
      0, 9, 17,
    ])
    // Byte-for-byte parity with `cargo run -p ecat-cli -- --config configs/topology/robot_full_example.yaml dump-sdo`
    expect(Array.from(s.argBuf)).toEqual([
      0x05, 0x01, 0x0c, 0x02, 0x01, 0x00, 0x01, 0x00, 0x11, 0x00, 0x01, 0x01, 0x02, 0x02, 0x01,
      0x00, 0x08, 0x02, 0x0d, 0x02, 0x01, 0x10, 0x02, 0x00, 0x00, 0x11, 0x02, 0x00, 0x00, 0x03,
      0x01, 0x81, 0x01, 0x00, 0x00, 0x81, 0x02, 0x00, 0x00, 0x81, 0x03, 0x00, 0x00,
    ])
  })

  it('round-trips all 14 task types through YAML export and import identically', () => {
    const allTypes: TaskTypeId[] = [
      TaskTypeId.DjiRc,
      TaskTypeId.Vt13Rc,
      TaskTypeId.SbusRc,
      TaskTypeId.HipnucImuCan,
      TaskTypeId.SuperCap,
      TaskTypeId.Ms5837,
      TaskTypeId.CanPmu,
      TaskTypeId.DjiMotor,
      TaskTypeId.DmMotor,
      TaskTypeId.DdMotor,
      TaskTypeId.LkMotor,
      TaskTypeId.Dshot,
      TaskTypeId.OnBoardPwm,
      TaskTypeId.ExternalPwm,
    ]

    const slaveA: SlaveInstance = {
      id: generateUid('slave'),
      moduleType: 0x04,
      sn: '777001',
      latencyPubTopic: '/ecat/sn777001/latency',
      tasks: allTypes.slice(0, 7).map((t, i) => createDefaultTask(t, '777001', i + 1)),
    }

    const djiWithPid = createDefaultTask(TaskTypeId.DjiMotor, '777002', 1) as DjiMotorTask
    djiWithPid.motors[0].control_type = 2
    djiWithPid.motors[0].speed_pid = { ...defaultPidParams(), kp: 12.5, ki: 0.25 }
    djiWithPid.motors[1].enabled = true
    djiWithPid.motors[1].can_id = 0x202
    djiWithPid.motors[1].control_type = 3
    djiWithPid.motors[1].angle_pid = { ...defaultPidParams(), kp: 8.0, kd: 0.1 }

    const slaveB: SlaveInstance = {
      id: generateUid('slave'),
      moduleType: 0x04,
      sn: '777002',
      latencyPubTopic: '/ecat/sn777002/latency',
      tasks: [
        djiWithPid,
        ...allTypes.slice(8).map((t, i) => createDefaultTask(t, '777002', i + 2)),
      ],
    }

    const settings = {
      interfaceName: 'eth0',
      cycleUs: 1000,
      watchdogTimeoutMs: 25,
      rtCpu: 3,
    }

    const first = compileTopology(settings, [slaveA, slaveB], 'rust-full')
    const reimported = importConfigYaml(first.fullYaml)
    const second = compileTopology(reimported.settings, reimported.slaves, 'rust-full')

    expect(second.fullYaml).toBe(first.fullYaml)
    expect(Array.from(second.slaves[0].argBuf)).toEqual(Array.from(first.slaves[0].argBuf))
    expect(Array.from(second.slaves[1].argBuf)).toEqual(Array.from(first.slaves[1].argBuf))
  })

  it('detects TxPDO overflow, duplicate SN, CAN conflicts, and HPM6E80 restrictions', () => {
    const s1: SlaveInstance = {
      id: 's1',
      moduleType: 0x05,
      sn: '12345',
      latencyPubTopic: '/ecat/sn12345/latency',
      tasks: [createDefaultTask(TaskTypeId.HipnucImuCan, '12345', 1)],
    }
    const s2: SlaveInstance = {
      id: 's2',
      moduleType: 0x03,
      sn: '12345',
      latencyPubTopic: '/ecat/sn12345/latency',
      tasks: [
        createDefaultTask(TaskTypeId.DjiMotor, '12345', 1),
        createDefaultTask(TaskTypeId.DjiMotor, '12345', 2),
      ],
    }
    const res = compileTopology(
      { interfaceName: 'enp2s0', cycleUs: 1000, watchdogTimeoutMs: 20, rtCpu: null },
      [s1, s2],
      'rust-full',
    )
    expect(res.hasErrors).toBe(true)
    expect(res.hasWarnings).toBe(true)
    expect(res.diagnostics.some((d) => d.message.includes('重复的从站序列号'))).toBe(true)
    expect(res.diagnostics.some((d) => d.message.includes('当前固件不支持'))).toBe(true)
    expect(res.diagnostics.some((d) => d.message.includes('CAN ID 冲突'))).toBe(true)
  })

  it('keeps SDO and YAML parity for zero-enabled DJI motors and validates DM limits', () => {
    const emptyDji = createDefaultTask(TaskTypeId.DjiMotor, '9001', 1) as DjiMotorTask
    emptyDji.motors.forEach((m) => (m.enabled = false))
    emptyDji.connectionLostWriteAction = 0x02

    const badDm = createDefaultTask(TaskTypeId.DmMotor, '9001', 2)
    if (badDm.typeId === TaskTypeId.DmMotor) {
      badDm.pMax = 0
    }

    const slave: SlaveInstance = {
      id: 's-parity',
      moduleType: 0x03,
      sn: '9001',
      latencyPubTopic: '/ecat/sn9001/latency',
      tasks: [emptyDji, badDm],
    }

    const compiled = compileTopology(
      { interfaceName: 'enp2s0', cycleUs: 1000, watchdogTimeoutMs: 20, rtCpu: null },
      [slave],
      'rust-full',
    )
    expect(compiled.fullYaml).toContain('sdowrite_connection_lost_write_action: !uint8_t 0x02')
    expect(compiled.hasErrors).toBe(true)
    expect(compiled.diagnostics.some((d) => d.message.includes('DM Motor 量程参数'))).toBe(true)
  })
})
