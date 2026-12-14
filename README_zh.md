<div align="center">

# AIMEtherCAT-Rust

**面向 AIMEtherCAT 生态的全栈纯 Rust EtherCAT 主站、协议栈、STM32H7/AX58100 从站固件、ROS 2 桥接与 Web 配置台**

与官方 [AIMEtherCAT](https://github.com/AIMEtherCAT/) EcatV2 生态逐字节线级兼容（`EcatV2_Master`、`EcatV2_AX58100_H750_Universal`、`EcatV2_AX58100_H723_Universal`、`TaskEditor`）

[![Rust](https://img.shields.io/badge/Rust-Edition_2024-DEA584?style=flat-square&logo=rust&logoColor=white)](https://www.rust-lang.org/)
[![no_std](https://img.shields.io/badge/Core-no__std_Ready-2E7D32?style=flat-square)](#工作区结构)
[![MCU](https://img.shields.io/badge/MCU-STM32H750_%7C_H723_+_AX58100-03234B?style=flat-square&logo=stmicroelectronics&logoColor=white)](firmware/aim-h7-universal/README.md)
[![ROS 2](https://img.shields.io/badge/ROS_2-Humble_%7C_Iron_%7C_Jazzy-22314E?style=flat-square&logo=ros&logoColor=white)](docs/ROS2_BRIDGE_zh.md)
[![CI](https://github.com/haoranyoung09-sys/AIMEtherCAT-Rust/actions/workflows/ci-rust.yml/badge.svg)](https://github.com/haoranyoung09-sys/AIMEtherCAT-Rust/actions/workflows/ci-rust.yml)
[![License](https://img.shields.io/badge/License-LGPL--2.1-blue?style=flat-square)](LICENSE)

[English](README.md) | 简体中文

[系统架构](#系统架构) · [核心特性](#核心特性) · [支持任务类型](#支持任务类型全部-14-种) · [快速开始](#快速开始) · [STM32H7 固件](#stm32h7-纯-rust-从站固件) · [ROS 2 桥接](#3-实时主站守护进程与-ros-2-桥接) · [开发路线](#开发路线)

在线 Web 配置台：**[TaskEditor (GitHub Pages)](https://haoranyoung09-sys.github.io/AIMEtherCAT-Rust/)**

</div>

---

## 项目简介

**AIMEtherCAT-Rust** 是面向 [AIMEtherCAT](https://github.com/AIMEtherCAT/) 机器人 EtherCAT 生态的全栈纯 Rust 实现。项目以单一 `#![no_std]` 协议库（`aim-ecat-protocol`）为核心事实源，统一覆盖上位机 EtherCAT 主站、诊断 CLI、1 kHz ROS 2 实时守护进程、Web 拓扑配置台，以及无需 C 代码或闭源 Beckhoff SSC 的 STM32H7 + AX58100 裸机从站固件。

> **核心亮点**
> - **与 EcatV2 逐字节兼容**：直接解析 `TaskEditor` 导出的未修改 `config.yaml`，生成与 C++ `EcatV2_Master` 完全一致的 SDO `arg_buf` 与小端序 PDO 帧。
> - **主从同源 `#![no_std]` 协议**：上位机 1 kHz 主站与 ~98.5 KB 裸机 STM32H750 / H723 固件共用同一套零堆分配编解码实现。
> - **无硬件全闭环仿真**：在宿主机直接运行 真实 Rust 主站 <-> AX58100 SPI/CoE 栈 <-> STM32 从站引擎 全链路联调，烧录前即可验证 SDO 握手、PDO 编解码与看门狗保护。

---

## 系统架构

```text
+---------------------------+        YAML (config.yaml)
|  apps/task-editor (Vue 3) | ----------------------------+
|  PDO 标尺 · SDO 十六进制  |                             |
+---------------------------+                             v
                                        +--------------------------------------+
+---------------------------+  127.0.0.1| apps/ecat-daemon  /  apps/ecat-cli   |
|  bridges/aim-bridge-ros2  | <=======> |  1 kHz RT 循环 · 看门狗 · Token 鉴权 |
|  custom_msgs (27 个 .msg) |  NDJSON   |  crates/aim-ecat-master (EcatMaster) |
|  rclpy 节点 · DDS 隔离    |           |  crates/aim-ecat-protocol (no_std)   |
+---------------------------+           +------------------+-------------------+
                                                           |
                     +-------------------------------------+-------------------------------------+
                     |                                     |                                     |
                     v                                     v                                     v
       +---------------------------+         +---------------------------+         +---------------------------+
       |   MockBackend (轻量仿真)  |         |  firmware-sim (全栈闭环)  |         |  STM32H750/H723 + AX58100 |
       |   虚拟 H750 从站          |         |  aim-ax58100 + slave-core |         |  firmware/aim-h7-universal|
       +---------------------------+         +---------------------------+         +---------------------------+
```

---

## 核心特性

- **原生兼容 TaskEditor YAML 配置**：直接解析 [AIMEtherCAT/TaskEditor](https://github.com/AIMEtherCAT/TaskEditor) 生成的未修改 `config.yaml`（完整支持 `!uint8_t`、`!uint16_t`、`!uint32_t`、`!float`、`!std::string` 等自定义标签），自动校验 `sdo_len` 与 PDO 越界/重叠，并编译出与 C++ `EcatV2_Master` 逐字节一致的 SDO `arg_buf`。
- **通用从站线级协议（`#![no_std]`）**：完整实现官方 `AimUniversalModule` 协议——支持 `H750UniversalModule`（`0x03`, 80/80 B）、`H750UniversalModule Large PDO V.`（`0x04`, 80/112 B）与 `HPM6E80UniversalModule`（`0x05`, 80/80 B）——覆盖 CoE SDO `0x1018:04`（序列号 SN）、`0x100A:00`（固件版本校验）、`0x8000:00`（`sdo_len`）、逐字节 PDO 参数握手（`send_arg`）及 `master_status`/`slave_status` 往返时延（RTT）测算。
- **全部 14 种官方任务编解码（`#![no_std]`）**：零堆分配覆盖电机执行器、遥控器、IMU、深度/电源传感器、超级电容、DSHOT600 与板载/外置 PWM。
- **容错机制与双仿真后端**：内置 `DeviceRegistry`、`Watchdog`、断线保护策略（`KeepLast` / `ResetToDefault`）、断线重连参数重发与输出恢复、异板 SN 误插拒绝，提供轻量级 `MockBackend` 与完整 `firmware-sim`（`aim-ax58100` + `aim-slave-core`）宿主机闭环仿真器。
- **纯 Rust STM32H7 + AX58100 从站固件**：基于 `embassy-stm32`、`aim-slave-core`（零堆分配、零 `unsafe`）与 `aim-ax58100`（SPI PDI 驱动、ESM 状态机、CoE Mailbox SDO 服务器、ETG.1000 SII EEPROM 镜像生成器），通过 Cargo Feature 同时支持 **STM32H750VB (480 MHz)** 与 **STM32H723ZG (550 MHz)**。
- **实时 ROS 2 桥接与 Web 配置台**：`ecat-daemon` 将 1 kHz 实时主站循环与 DDS 抖动完全隔离，提供严格锁定 `127.0.0.1` 且强制 Token 鉴权的 NDJSON 桥接服务；`apps/task-editor` 提供轻量级 Vue 3 + TypeScript 拓扑工作台，支持 PDO 内存标尺、SDO 字节流高亮对照与实时冲突诊断。

---

## 支持任务类型（全部 14 种）

全部 14 种官方 AIMEtherCAT 任务均以 `#![no_std]` 实现于 [`crates/aim-ecat-protocol`](crates/aim-ecat-protocol)：

| Type ID | 任务名称 | 分类 | TxPDO (Read) | RxPDO (Write) | 核心能力 |
| --- | --- | --- | --- | --- | --- |
| `0x01` | `DJIRC` | 遥控器 | 19 B | 0 B | DJI DBUS / DR16 摇杆、拨杆、键鼠数据 |
| `0x02` | `LK_MOTOR` | 电机执行器 | 8 B / 32 B | 3–8 B | 瓴控电机，完整支持全部 8 种单机与 4 电机广播模式 |
| `0x03` | `HIPNUC_IMU` | 传感器 | 21 B | 0 B | 超核 HIPNUC CAN HI92 四元数、加速度计、陀螺仪 |
| `0x04` | `DSHOT` | PWM / 电调 | 0 B | 8 B | 4 路 DSHOT600（`4 × u16`） |
| `0x05` | `DJI_MOTOR` | 电机执行器 | `9 × N` B | `3 × N` B | 大疆电机，支持电流 / 速度 / 单圈位置板载 PID |
| `0x06` | `ONBOARD_PWM` | PWM / 电调 | 0 B | 8 B | 板载 4 路定时器 PWM（`4 × u16`） |
| `0x07` | `EXTERNAL_PWM` | PWM / 电调 | 0 B | `2 × ch` B | 外置 UART 16 路舵机板 PWM |
| `0x08` | `MS5837_30BA` | 传感器 | 9 B | 0 B | I2C 水深 / 气压 / 温度传感器 |
| `0x0A` | `PMU_CAN` | 电源管理 | 7 B | 0 B | UAVCAN CAN PMU（IEEE-754 `f16` 遥测） |
| `0x0B` | `SBUSRC` | 遥控器 | 24 B | 0 B | SBUS 16 通道接收机与状态标志位 |
| `0x0C` | `DM_MOTOR` | 电机执行器 | 9 B | 9 B / 5 B | 达妙电机（MIT / 位置限速 / 速度模式） |
| `0x0D` | `SUPER_CAP` | 电源管理 | 7 B | 4 B | 超级电容功率控制与状态回传 |
| `0x0E` | `VT13_RC` | 遥控器 | 18 B | 0 B | DJI VT13 图传遥控器 |
| `0x0F` | `DD_MOTOR` | 电机执行器 | `9 × N` B | `3 × N` B | 本末直驱电机（Direct Drive） |

---

## 工作区结构

| 目录 | 层级 | 说明 |
| --- | --- | --- |
| [`crates/aim-ecat-protocol`](crates/aim-ecat-protocol) | L0 协议层 | `#![no_std]` 线级 PDO 帧（`UniversalRxPdo`/`UniversalTxPdo`、`ArgTransferFrame`）、小端序编解码（含 `f16`）、14 种官方任务编解码与 SDO 参数序列化，以及 `std` 下的 TaskEditor YAML 解析校验器。 |
| [`crates/aim-ecat-master`](crates/aim-ecat-master) | L1 主站层 | `DeviceRegistry`、`AimUniversalModule` 握手与热恢复状态机、`EcatMaster` 周期主站循环、`TransportBackend` 与 `MockBackend`、`Watchdog`、`DoubleBuffer`、`RtConfig`、`JitterStats` 与 `LatencyStats`。 |
| [`apps/ecat-cli`](apps/ecat-cli) | 调试 CLI | 提供 `validate`、`dump-sdo`、`scan`、`monitor`、`jog`、`export-sii` 子命令，用于配置校验、SDO 排查、硬件点动与全闭环仿真联调。 |
| [`apps/ecat-daemon`](apps/ecat-daemon) | 实时主站守护进程 | 1 kHz 实时 EtherCAT 主站循环 + 严格锁定 `127.0.0.1` 的强制 Token 鉴权 NDJSON 桥接服务（支持急停与看门狗自动归零）。 |
| [`bridges/aim-bridge-ros2`](bridges/aim-bridge-ros2) | ROS 2 桥接层 | 14 任务 ROS 2 拓扑 Manifest 路由、`custom_msgs`（27 个 `.msg` 接口包）、`aim_ecat_ros2_bridge`（`rclpy` 节点）与 CycloneDDS / FastDDS 网卡隔离模板。 |
| [`apps/task-editor`](apps/task-editor) | Web 配置台 | 基于 Vue 3 + TypeScript 的轻量级 EtherCAT 拓扑配置器，支持 PDO 内存标尺、SDO 字节流高亮对照、实时冲突诊断与 YAML 双向导入导出。 |
| [`firmware/aim-slave-core`](firmware/aim-slave-core) | STM32 从站核心 | 纯 `#![no_std]`（零堆分配、零 `unsafe`）从站运行时引擎：逐字节参数握手、14 种任务动态实例化、大疆板载速度/单圈位置 PID、CAN/UART/I2C/DSHOT600 编解码与断线安全保护。 |
| [`firmware/aim-ax58100`](firmware/aim-ax58100) | AX58100 协议栈 | 纯 `#![no_std]` ASIX AX58100/ET1100 SPI PDI 驱动、ESM 状态机（INIT/PRE-OP/SAFE-OP/OP）、CoE Mailbox SDO 服务器与 ETG.1000 SII EEPROM 镜像生成器（含主机闭环仿真器）。 |
| [`firmware/aim-h7-universal`](firmware/aim-h7-universal) | STM32H7 固件 | 基于 `embassy-stm32` 的纯 Rust 裸机固件，通过 Cargo Feature 同时支持 STM32H750VB (480 MHz) 与 STM32H723ZG (550 MHz) 及标准/大 PDO 模式。 |

---

## 环境要求

| 组件 | 版本 / 要求 | 用途 |
| --- | --- | --- |
| Rust 工具链 | Edition `2024`，Cargo resolver `3` | 编译与测试所有上位机 crate、CLI、守护进程与闭环仿真 |
| ARM 目标与 `probe-rs` | `thumbv7em-none-eabihf`、`probe-rs-tools` | 可选：交叉编译并烧录 `firmware/aim-h7-universal` |
| Node.js | `>= 20`（CI 使用 Node 22） | 可选：本地构建并启动 `apps/task-editor` 生产服务 |
| ROS 2 与 Python 3 | Humble / Iron / Jazzy（`colcon`、`rclpy`） | 可选：运行 `bridges/aim-bridge-ros2`（纯 Python 联调客户端不依赖 ROS 2） |

---

## 快速开始

### 1. 编译与测试

```bash
# 运行工作区全部单元测试与 主站 <-> STM32/AX58100 全闭环集成测试
cargo test --workspace

# 验证 L0 协议层与从站核心在裸机 no_std 模式下编译通过
cargo check -p aim-ecat-protocol -p aim-slave-core -p aim-ax58100 --no-default-features

# 编译 Release 生产产物（ecat-cli、ecat-daemon）
cargo build --release --workspace
```

### 2. 运行诊断工具 `ecat-cli`

```bash
# 校验 TaskEditor YAML（检查 sdo_len、PDO 越界与偏移重叠）
./target/release/ecat-cli --config configs/topology/ax58100_bench.yaml validate
./target/release/ecat-cli --config configs/topology/robot_full_example.yaml validate

# 导出编译后的 SDO arg_buf 十六进制字节流（便于与下位机固件逐字节核对）
./target/release/ecat-cli --config configs/topology/ax58100_bench.yaml dump-sdo

# 扫描总线并读取从站序列号（0x1018:04）与固件版本（0x100A:00）
./target/release/ecat-cli scan

# 运行完整 SDO 参数握手 + 1 kHz 周期监控（MockBackend 轻量仿真）
./target/release/ecat-cli --config configs/topology/robot_full_example.yaml monitor -n 500

# 使用纯 Rust STM32 从站固件 + AX58100 SPI/CoE 栈全闭环仿真联调
./target/release/ecat-cli --config configs/topology/robot_full_example.yaml --backend firmware-sim monitor -n 200

# 安全点动测试：对从站 0 的任务 0（0 号电机槽位）施加限幅电流并自动归零停机
./target/release/ecat-cli jog --slave 0 --task 0 --motor-idx 0 --value 500 --duration-ms 300

# 导出可直接烧录到 AX58100 的 512B ETG.1000 SII EEPROM 镜像（自动生成 CRC-8 校验）
./target/release/ecat-cli export-sii --module h750-large --sn 1008601 --out ax58100_h750_large.bin
```

### 3. 实时主站守护进程与 ROS 2 桥接

以生产模式启动 `ecat-daemon`（严格锁定 `127.0.0.1:18750`，自动生成 256-bit 临时会话 Token）：

```bash
./target/release/ecat-daemon \
  --config configs/topology/robot_full_example.yaml \
  --backend firmware-sim \
  --port 18750 \
  --ephemeral-token-file .run/ecat-daemon.token
```

无 ROS 2 环境下可直接使用仅依赖 Python 标准库的联调客户端验证鉴权、遥测流与限幅点动：

```bash
python bridges/aim-bridge-ros2/ros2/aim_ecat_ros2_bridge/aim_ecat_ros2_bridge/client.py \
  --port 18750 \
  --token-file .run/ecat-daemon.token \
  --hz 50 \
  --samples 5 \
  --jog-topic /ecat/sn4587574/app1/write \
  --jog-cmd 800
```

完整的 `colcon` 编译、`custom_msgs` 接口说明、DDS 网卡隔离与 `ros2 launch` 用法请参考 [`docs/ROS2_BRIDGE_zh.md`](docs/ROS2_BRIDGE_zh.md)。

### 4. Web 配置台（TaskEditor）

可直接访问在线托管版本 **[haoranyoung09-sys.github.io/AIMEtherCAT-Rust](https://haoranyoung09-sys.github.io/AIMEtherCAT-Rust/)**，或在本地构建并以 `127.0.0.1:4173` 生产模式启动：

```bash
cd apps/task-editor
npm install
npm run start
# 或一键执行测试、生产构建并重启本地生产服务：
npm run restart:prod
```

---

## STM32H7 纯 Rust 从站固件

`firmware/aim-h7-universal` 作为独立 Cortex-M7F 裸机工程与宿主机工作区解耦，通过 Cargo Feature 切换目标芯片与 PDO 规格：

| 构建目标 | 编译命令（`firmware/aim-h7-universal`） | 实测 Flash / DTCM RAM 占用 | 说明 |
| --- | --- | --- | --- |
| **STM32H750VB (标准)** | `cargo build --release` | **98.52 KB** / 128 KB · **17.02 KB** / 128 KB | 480 MHz，`ProductCode = 0x03`（80 B / 80 B） |
| **STM32H750VB (大 PDO)** | `cargo build --release --features large-pdo` | **98.53 KB** / 128 KB · **17.02 KB** / 128 KB | 480 MHz，`ProductCode = 0x04`（80 B / 112 B） |
| **STM32H723ZG (标准)** | `cargo build --release --no-default-features --features h723` | **98.78 KB** / 1024 KB · **17.02 KB** / 128 KB | 550 MHz，`ProductCode = 0x03`（80 B / 80 B） |
| **STM32H723ZG (大 PDO)** | `cargo build --release --no-default-features --features h723,large-pdo` | **98.79 KB** / 1024 KB · **17.02 KB** / 128 KB | 550 MHz，`ProductCode = 0x04`（80 B / 112 B） |

```bash
rustup target add thumbv7em-none-eabihf
cargo install probe-rs-tools

cd firmware/aim-h7-universal
cargo run --release
```

默认 PCB 引脚分配（SPI1、FDCAN1/2、USART1/3、TIM1、I2C1、IWDG1）及 `STM32H723ZGTx` 烧录命令详见 [`firmware/aim-h7-universal/README.md`](firmware/aim-h7-universal/README.md)。

---

## 文档与示例配置

| 文档 / 文件 | 说明 |
| --- | --- |
| [`docs/USER_GUIDE_zh.md`](docs/USER_GUIDE_zh.md) | 完整实战操作教程：环境搭建、Web TaskEditor 配置流程、`ecat-cli` 全命令演示、YAML 调优、Rust 集成示例与 FAQ。 |
| [`docs/ROS2_BRIDGE_zh.md`](docs/ROS2_BRIDGE_zh.md) | ROS 2 桥接联调教程：`ecat-daemon` 鉴权启动、`custom_msgs` 编译、CycloneDDS / FastDDS 网卡隔离与 `ros2 topic/service` 调试示例。 |
| [`docs/ax58100_pdo_map.md`](docs/ax58100_pdo_map.md) | AIMEtherCAT Universal Module SDO/PDO 握手状态机与 14 种任务字节偏移规范。 |
| [`firmware/aim-h7-universal/README.md`](firmware/aim-h7-universal/README.md) | 纯 Rust STM32H750 / H723 + AX58100 固件构建矩阵、默认引脚定义与 `probe-rs` 烧录指南。 |
| [`configs/topology/ax58100_bench.yaml`](configs/topology/ax58100_bench.yaml) | 单从站桌面联调 TaskEditor 配置（大疆电机 + 超核 IMU + DJI RC）。 |
| [`configs/topology/robot_full_example.yaml`](configs/topology/robot_full_example.yaml) | 多任务大 PDO（`0x04`）机器人配置（DJI RC + DM MIT + LK 广播 4 电机 + 超电 + 超核 IMU）。 |

---

## 安全与运行规范

- **仅限本地回环监听**：`ecat-daemon`（`127.0.0.1:18750`）与 `apps/task-editor` 生产服务（`127.0.0.1:4173`）严格绑定至 `127.0.0.1`，严禁将开发服务器或未鉴权控制接口暴露在 `0.0.0.0`。
- **强制控制鉴权**：`ecat-daemon` 强制要求至少 16 字符的会话密钥（或使用 `--ephemeral-token-file` 生成 256-bit 临时密钥存入已被 `.gitignore` 忽略的 `.run/`），严禁将密钥硬编码或提交至版本库。
- **硬件安全保护**：上层节点断连或看门狗超时后，主站将按任务的 `ConnectionLostAction` 自动将执行器输出置零；真机部署时请务必使用提供的 CycloneDDS / FastDDS 配置将 DDS 流量与物理 EtherCAT 网口隔离。
- **真机网卡传输层说明**：物理网卡直连（`--mock false`）已在 `aim_ecat_master::TransportBackend` 完成抽象，待接入 Linux 原生 `ethercrab` / SOEM 后端；当前默认内置 `mock` 与全栈 `firmware-sim` 两种仿真后端开箱即用。

---

## 开发路线

- [x] **第一阶段 — 协议栈、主站、CLI 与 Web 配置台**：`#![no_std]` 线级协议、14 种官方任务编解码、TaskEditor YAML 兼容、`EcatMaster` 容错恢复、`ecat-cli` 与 Vue 3 TaskEditor。
- [x] **第一阶段扩展 — 纯 Rust STM32H7 + AX58100 从站固件栈**：`aim-slave-core`、`aim-ax58100`（SPI PDI / CoE / SII）、`aim-h7-universal` Embassy 固件（H750VB & H723ZG）及宿主机全闭环仿真。
- [x] **第二阶段 — ROS 2 桥接与实时守护进程**：1 kHz `ecat-daemon`、`127.0.0.1` Token 鉴权 NDJSON 桥接、`custom_msgs`（27 个 `.msg`）、`aim_ecat_ros2_bridge` 与 DDS 网卡隔离模板。
- [ ] **第二阶段扩展 — Linux 真机网卡后端**：基于 `ethercrab` / SOEM 实现 `TransportBackend` 并结合 `SCHED_FIFO` 实时调优支持 `--mock false`。
- [ ] **第三阶段 — 纯 Rust 电控与多语言扩展**：`aim-ctrl-core`、共享内存 IPC 桥接及 C / Python FFI 绑定。

---

## 开源协议

本项目基于 **GNU Lesser General Public License v2.1 (LGPL-2.1)** 开源，详情请见 [LICENSE](LICENSE)。

协议帧布局、任务 ID 与 YAML 配置格式严格对齐上游 [AIMEtherCAT](https://github.com/AIMEtherCAT/) 生态。
