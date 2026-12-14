# AIMEtherCAT-Rust

[English](README.md) | [简体中文](README_zh.md)

面向 **[AIMEtherCAT](https://github.com/AIMEtherCAT/)** 生态的 Rust EtherCAT 主站、协议栈与诊断工具链，全面对齐官方 `EcatV2_Master`、`EcatV2_AX58100_H750_Universal`、`EcatV2_AX58100_H723_Universal` 与 `TaskEditor`。

---

## 核心特性（对齐 AIMEtherCAT EcatV2）

- **原生兼容 TaskEditor YAML 配置**：直接解析 [AIMEtherCAT/TaskEditor](https://github.com/AIMEtherCAT/TaskEditor) 生成的未修改 `config.yaml`（完整支持 `!uint8_t`、`!uint16_t`、`!uint32_t`、`!float`、`!std::string` 等自定义 YAML 标签），自动校验 `sdo_len` 与 PDO 越界/重叠，并编译出与 C++ `EcatV2_Master` 逐字节一致的 SDO `arg_buf`。
- **通用从站线级协议（`#![no_std]`）**：完整实现官方 `AimUniversalModule` 协议——支持 `H750UniversalModule`（`0x03`, 80/80B）、`H750UniversalModule Large PDO V.`（`0x04`, 80/112B）和 `HPM6E80UniversalModule`（`0x05`, 80/80B）——包含 CoE SDO `0x1018:04`（序列号 SN）、`0x100A:00`（固件版本校验）、`0x8000:00`（`sdo_len`）、逐字节 PDO 参数握手（`send_arg`）及 `master_status`/`slave_status` 往返时延（RTT）测算。
- **全部 14 种官方任务编解码（`#![no_std]`）**：
  - **电机执行器**：大疆电机（`0x05`，电流/速度/单圈位置板载 PID）、达妙电机（`0x0C`，MIT/位置限速/速度）、瓴控电机（`0x02`，全部 8 种单机与广播模式）、本末直驱电机（`0x0F`）。
  - **遥控器**：DJI DBUS/DR16（`0x01`）、SBUS 16 通道（`0x0B`）、DJI VT13 图传遥控（`0x0E`）。
  - **传感器与电源**：超核 HIPNUC IMU CAN HI92（`0x03`）、MS5837-30BA 深度气压计（`0x08`）、UAVCAN CAN PMU（`0x0A`，IEEE-754 `f16`）、超级电容（`0x0D`）。
  - **PWM / 电调**：DSHOT600（`0x04`）、板载 4 路 PWM（`0x06`）、外置 UART 16 路舵机板 PWM（`0x07`）。
- **容错与虚拟从站仿真**：实现 `DeviceRegistry`、`Watchdog`、断线保护策略（`KeepLast` / `ResetToDefault`）、断线重连参数重发与输出恢复、异板 SN 误插拒绝，以及高保真 `MockBackend` STM32H750 虚拟从站固件仿真器。

---

## 工作区结构

| Crate / 应用 | 层级 | 说明 |
| --- | --- | --- |
| [`crates/aim-ecat-protocol`](crates/aim-ecat-protocol) | **L0 协议层** | `#![no_std]` 线级 PDO 帧（`UniversalRxPdo`/`UniversalTxPdo`、`ArgTransferFrame`）、小端序编解码（含 `f16`）、14 种官方任务编解码与 SDO 参数序列化，以及 `std` 下的 TaskEditor YAML 解析校验器。 |
| [`crates/aim-ecat-master`](crates/aim-ecat-master) | **L1 主站层** | `DeviceRegistry`、`AimUniversalModule` 握手与热恢复状态机、`EcatMaster` 周期主站循环、`TransportBackend` 与 `MockBackend` 虚拟从站仿真器、`Watchdog`、`DoubleBuffer`、`RtConfig`、`JitterStats` 与 `LatencyStats`。 |
| [`apps/ecat-cli`](apps/ecat-cli) | **调试 CLI** | 提供 `validate`、`dump-sdo`、`scan`、`monitor`、`jog` 子命令，用于配置校验、SDO 字节排查与无硬件联调。 |
| [`apps/task-editor`](apps/task-editor) | **Web 配置台** | 基于 Vue 3 + TypeScript 的轻量级双标签页 EtherCAT 拓扑配置器，支持 PDO 内存标尺、SDO 字节流高亮对照、实时冲突诊断与 YAML 双向导入导出。 |
| [`firmware/aim-slave-core`](firmware/aim-slave-core) | **STM32 从站核心** | 纯 `#![no_std]`（零堆分配、零 `unsafe`）从站运行时引擎：逐字节参数握手、14 种任务动态实例化、大疆板载速度/单圈位置 PID、CAN/UART/I2C/DSHOT600 编解码与断线安全保护。 |
| [`firmware/aim-ax58100`](firmware/aim-ax58100) | **AX58100 协议栈** | 纯 `#![no_std]` ASIX AX58100/ET1100 SPI PDI 驱动、ESM 状态机（INIT/PRE-OP/SAFE-OP/OP）与 CoE Mailbox SDO 服务器（含主机闭环联调仿真器）。 |
| [`firmware/aim-h7-universal`](firmware/aim-h7-universal) | **STM32H7 固件** | 基于 `embassy-stm32` 的纯 Rust 裸机固件，通过 Cargo Feature 同时支持 **STM32H750VB (480 MHz)** 与 **STM32H723ZG (550 MHz)** 及标准/大 PDO 模式。 |

### 配置与文档

- [`docs/USER_GUIDE_zh.md`](docs/USER_GUIDE_zh.md) — **完整实战操作教程**（环境搭建、Web TaskEditor 配置流程、`ecat-cli` 全命令演示、YAML 调优、Rust 集成示例与 FAQ）
- [`docs/ax58100_pdo_map.md`](docs/ax58100_pdo_map.md) — AIMEtherCAT Universal Module SDO/PDO 握手与 14 种任务字节偏移规范
- [`configs/topology/ax58100_bench.yaml`](configs/topology/ax58100_bench.yaml) — 单从站桌面联调 TaskEditor 配置（大疆电机 + 超核 IMU + DJI RC）
- [`configs/topology/robot_full_example.yaml`](configs/topology/robot_full_example.yaml) — 多任务大 PDO（`0x04`）机器人配置（DJI RC + DM MIT + LK 广播 4 电机 + 超电 + 超核 IMU）

---

## 快速开始

### 环境要求

- [Rust](https://www.rust-lang.org/tools/install) 工具链（Edition `2024`，Cargo resolver `3`）

### 编译与测试

```bash
# 运行工作区全部单元测试与集成测试（含 SDO 握手与断线热恢复测试）
cargo test

# 验证 L0 协议层在裸机 no_std 模式下编译通过
cargo check -p aim-ecat-protocol --no-default-features
```

### 运行 `ecat-cli`

```bash
# 校验 TaskEditor YAML（检查 sdo_len、PDO 越界与偏移重叠）
cargo run -p ecat-cli -- --config configs/topology/ax58100_bench.yaml validate
cargo run -p ecat-cli -- --config configs/topology/robot_full_example.yaml validate

# 导出编译后的 SDO arg_buf 十六进制字节流（便于与下位机固件逐字节核对）
cargo run -p ecat-cli -- --config configs/topology/ax58100_bench.yaml dump-sdo

# 扫描总线并读取从站序列号（0x1018:04）与固件版本（0x100A:00）
cargo run -p ecat-cli -- scan

# 运行完整 SDO 参数握手 + 1 kHz 周期监控（打印 RTT 时延、抖动与全任务解码遥测）
cargo run -p ecat-cli -- --config configs/topology/robot_full_example.yaml monitor -n 500

# 安全点动测试：对从站 0 的任务 0（0 号电机槽位）施加限幅电流并自动归零停机
cargo run -p ecat-cli -- jog --slave 0 --task 0 --motor-idx 0 --value 500 --duration-ms 300

# 使用真实纯 Rust STM32 从站固件 + AX58100 SPI/CoE 仿真栈联调（验证全部 SDO/PDO/CAN 链路）
cargo run -p ecat-cli -- --config configs/topology/robot_full_example.yaml --backend firmware-sim monitor -n 200

# 导出可直接烧录到 AX58100 的 512B ETG.1000 SII EEPROM 镜像（自动生成 CRC-8 校验）
cargo run -p ecat-cli -- export-sii --module h750-large --sn 1008601 --out ax58100_h750_large.bin
```

---

## 开源协议

详情请见 [LICENSE](LICENSE)。
