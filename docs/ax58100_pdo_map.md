# STM32H750 + AX58100 EtherCAT PDO 协议对照表

本文件用于对齐上位机 `aim-ecat-protocol`（L0）与下位机 STM32H750 + AX58100 固件的 PDO 内存布局（小端序 Little-Endian）。

## 1. RxPDO（Master -> Slave，100 Bytes）

| 偏移 (Bytes) | 字段 | 类型 | 说明 |
| --- | --- | --- | --- |
| `0..2` | `seq` | `u16` | 主站周期递增序号，供从站看门狗检测 |
| `2..4` | `control_word` | `u16` | bit0: 使能输出；bit1: 清除故障 |
| `4..100` | `can_tx[0..8]` | `[CanSlot; 8]` | 8 个 CAN 发送槽位，每个 12 Bytes |

## 2. TxPDO（Slave -> Master，104 Bytes）

| 偏移 (Bytes) | 字段 | 类型 | 说明 |
| --- | --- | --- | --- |
| `0..2` | `ack_seq` | `u16` | 从站回显最近收到的 `seq` |
| `2..4` | `status_word` | `u16` | bit0: 就绪；bit1: 故障；bit2: 看门狗触发 |
| `4..8` | `timestamp_us` | `u32` | 从站本地微秒时间戳 |
| `8..104` | `can_rx[0..8]` | `[CanSlot; 8]` | 8 个 CAN 接收槽位，每个 12 Bytes |

## 3. `CanSlot` 结构（12 Bytes）

| 偏移 (Bytes) | 字段 | 类型 | 说明 |
| --- | --- | --- | --- |
| `0..2` | `can_id` | `u16` | CAN 帧 ID |
| `2` | `flags` | `u8` | bit0..3: DLC；bit4: CAN 总线号(0/1)；bit7: 有效位 |
| `3` | `_reserved` | `u8` | 对齐保留字节 |
| `4..12` | `data` | `[u8; 8]` | CAN 载荷 |

> 注：实际接入现有 STM32H750 固件时，若固件已有既定 ESI XML / PDO 结构，只需按字节偏移直接替换 `crates/aim-ecat-protocol/src/pdo.rs` 中的结构体定义即可。
