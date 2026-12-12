# AIMEtherCAT Universal Module 协议与 PDO/SDO 映射规范

本文件严格对齐官方 [AIMEtherCAT](https://github.com/AIMEtherCAT/) 生态（`EcatV2_Master`、`EcatV2_AX58100_H750_Universal`、`EcatV2_AX58100_H723_Universal`、`TaskEditor`），全协议均为**小端序（Little-Endian）**。

---

## 1. 支持的通用从站模块（`DeviceRegistry`）

| Vendor ID | Product Code | 模块名称 | RxPDO 载荷 | TxPDO 载荷 | 最低固件版本 |
| --- | --- | --- | --- | --- | --- |
| `0x00000000` | `0x03` | `H750UniversalModule` | 80 B (+1 B 状态 = 81 B) | 80 B (+1 B 状态 = 81 B) | `8` |
| `0x00000000` | `0x04` | `H750UniversalModule (Large PDO V.)` | 80 B (+1 B 状态 = 81 B) | 112 B (+1 B 状态 = 113 B) | `8` |
| `0x00000000` | `0x05` | `HPM6E80UniversalModule` | 80 B (+1 B 状态 = 81 B) | 80 B (+1 B 状态 = 81 B) | `1` |

---

## 2. CoE SDO 配置对象（PRE_OP -> SAFE_OP）

| Index:Subindex | 方向 | 类型 | 说明 |
| --- | --- | --- | --- |
| `0x1018:04` | Read | `u32` (LE) | 从站 32 位硬件序列号（`sn<N>`），用于匹配 TaskEditor YAML 及热插拔防误插校验 |
| `0x100A:00` | Read | 3B ASCII | 从站固件版本号（如 `"008"`），须 `>= min_sw_rev` |
| `0x8000:00` | Write | `u16` (LE) | 动态任务参数缓冲区总字节数 `sdo_len` |

---

## 3. 线级 PDO 帧格式与握手状态机

### 3.1 RxPDO（Master -> Slave，`outputs`）

| 偏移 | 字段 | 类型 | 说明 |
| --- | --- | --- | --- |
| `0` | `master_status` | `u8` | `1`=请求重启；`2`=发送参数(`MASTER_SENDING_ARGUMENTS`)；`3`=就绪(`MASTER_READY`)；`4..=250`=RTT 递增序号（`250 -> 5` 回绕） |
| `1..1+80` | `master_to_slave_buf` | `[u8; 80]` | 参数握手期间承载 `[idx_lo, idx_hi, val]`；OP 期间按任务 `pdowrite_offset` 紧凑排布 |

### 3.2 TxPDO（Slave -> Master，`inputs`）

| 偏移 | 字段 | 类型 | 说明 |
| --- | --- | --- | --- |
| `0` | `slave_status` | `u8` | `1`=初始化(`SLAVE_INITIALIZING`)；`2`=参数接收就绪(`SLAVE_READY`)；`3`=确认进入 OP(`SLAVE_CONFIRM_READY`)；OP 期间回显 `master_status` |
| `1..1+N` | `slave_to_master_buf` | `[u8; 80]` 或 `[u8; 112]` | 参数握手期间回显 `[idx_lo, idx_hi, val]`；OP 期间按任务 `pdoread_offset` 紧凑排布 |

### 3.3 逐字节动态任务参数握手（`send_arg`）

1. 主站将 `arg_buf` 编码为 `[task_count: u8, task_1_type: u8, task_1_sdowrite..., task_2_type: u8, ...]`（总长 `sdo_len` 字节）。
2. `master_status = 2` 时，主站按 1-based 索引 `idx = 1..=sdo_len` 在 `master_to_slave_buf[0..3]` 发送 `[idx_lo, idx_hi, arg_buf[idx-1]]`。
3. 从站将收到的 3 字节原样回显到 `slave_to_master_buf[0..3]`；主站校验一致后递增 `idx`。
4. 全部字节确认完毕且 `slave_status == 2` 时，主站写入各任务安全初值（若为断线重连则恢复备份输出缓冲），并将 `master_status` 置为 `3`。
5. 从站回复 `slave_status == 3`（`SLAVE_CONFIRM_READY`）后，系统正式进入周期性 PDO 与 RTT 测延状态。

---

## 4. 14 种官方任务类型与 PDO 长度对照表

| Type ID | 任务名 | TxPDO (Read) | RxPDO (Write) | 对应模块 (`aim-ecat-protocol`) |
| --- | --- | --- | --- | --- |
| `0x01` | `DJIRC` | 19 B | 0 B | `devices::rc::DjiRcFrame` |
| `0x02` | `LK_MOTOR` | 8 B (单机) / 32 B (广播) | 3/5/6/7/8 B (8 种模式) | `devices::lk_motor` |
| `0x03` | `HIPNUC_IMU` | 21 B (`quat+accel+gyro`) | 0 B | `devices::imu::ImuFrame` |
| `0x04` | `DSHOT` | 0 B | 8 B (`4 × u16`) | `devices::pwm::DshotCmd` |
| `0x05` | `DJI_MOTOR` | `9 × N` B | `3 × N` B | `devices::dji` |
| `0x06` | `ONBOARD_PWM` | 0 B | 8 B (`4 × u16`) | `devices::pwm::OnBoardPwmCmd` |
| `0x07` | `EXTERNAL_PWM` | 0 B | `2 × ch` B (最多 16 路) | `devices::pwm::ExternalPwmCmd` |
| `0x08` | `MS5837_30BA` | 9 B | 0 B | `devices::sensors::Ms5837Frame` |
| `0x0A` | `PMU_CAN` | 7 B (`3 × f16 + online`) | 0 B | `devices::sensors::CanPmuFrame` |
| `0x0B` | `SBUSRC` | 24 B (16 通道 + flags) | 0 B | `devices::rc::SbusRcFrame` |
| `0x0C` | `DM_MOTOR` | 9 B | 9 B (MIT/Pos) / 5 B (Speed) | `devices::damiao` |
| `0x0D` | `SUPER_CAP` | 7 B | 4 B | `devices::sensors::SuperCap*` |
| `0x0E` | `VT13_RC` | 18 B | 0 B | `devices::rc::Vt13RcFrame` |
| `0x0F` | `DD_MOTOR` | `9 × N` B | `3 × N` B | `devices::dd_motor` |

---

## 5. 断线保护策略（`ConnectionLostAction`）

- `0x01`（`KeepLast`）：保持断线前最后一次控制指令或遥测。
- `0x02`（`ResetToDefault`）：控制端重置为各任务 `init_value`（如零电流/禁能/初始脉宽）；遥测端发布清零空帧。
- 热插拔恢复时，若原槽位接入了不同序列号（`SN`）的板卡，主站自动拒绝恢复（`RecoveryRejected`）以防止错误配置驱动执行器。
