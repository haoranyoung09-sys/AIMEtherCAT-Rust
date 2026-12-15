<div align="center">

# AIMEtherCAT-Rust

**面向 AIMEtherCAT 生态的全栈纯 Rust EtherCAT 主站、协议栈、电控核心、STM32H7/AX58100 从站固件、ROS 2 桥接与 Web 配置台**

与官方 [AIMEtherCAT](https://github.com/AIMEtherCAT/) EcatV2 生态逐字节线级兼容（`EcatV2_Master`、`EcatV2_AX58100_H750_Universal`、`EcatV2_AX58100_H723_Universal`、`TaskEditor`）

[![Rust](https://img.shields.io/badge/Rust-Edition_2024-DEA584?style=flat-square&logo=rust&logoColor=white)](https://www.rust-lang.org/)
[![no_std](https://img.shields.io/badge/Core-no__std_Ready-2E7D32?style=flat-square)](#项目结构)
[![MCU](https://img.shields.io/badge/MCU-STM32H750_%7C_H723_+_AX58100-03234B?style=flat-square&logo=stmicroelectronics&logoColor=white)](firmware/aim-h7-universal/README.md)
[![ROS 2](https://img.shields.io/badge/ROS_2-Humble_%7C_Iron_%7C_Jazzy-22314E?style=flat-square&logo=ros&logoColor=white)](docs/ROS2_BRIDGE_zh.md)
[![CI](https://github.com/haoranyoung09-sys/AIMEtherCAT-Rust/actions/workflows/ci-rust.yml/badge.svg)](https://github.com/haoranyoung09-sys/AIMEtherCAT-Rust/actions/workflows/ci-rust.yml)
[![License](https://img.shields.io/badge/License-LGPL--2.1-blue?style=flat-square)](LICENSE)

[English](README.md) | 简体中文

[系统架构](#系统架构) · [项目结构](#项目结构) · [支持任务类型](#支持任务类型全部-14-种) · [操作使用教程](#操作使用教程) · [STM32H7 固件](#stm32h7-纯-rust-从站固件) · [开发路线](#开发路线)

在线 Web 配置台：**[TaskEditor (GitHub Pages)](https://haoranyoung09-sys.github.io/AIMEtherCAT-Rust/)**

</div>

---

## 项目简介

**AIMEtherCAT-Rust** 是面向 [AIMEtherCAT](https://github.com/AIMEtherCAT/) 机器人 EtherCAT 生态的全栈纯 Rust 实现。项目以单一 `#![no_std]` 协议库（`aim-ecat-protocol`）为核心事实源，统一覆盖上位机 ETG.1000 EtherCAT 主站（支持 Linux `AF_PACKET` 真实网卡与全闭环仿真）、纯 Rust 电控算法核心、诊断 CLI、1 kHz ROS 2 实时守护进程、C/C++/Python FFI、Web 拓扑配置台，以及无需 C 代码或闭源 Beckhoff SSC 的 STM32H7 + AX58100 裸机从站固件。

> [!NOTE]
> **核心亮点**
> - **与 EcatV2 逐字节兼容**：直接解析 `TaskEditor` 导出的未修改 `config.yaml`，生成与 C++ `EcatV2_Master` 完全一致的 SDO `arg_buf` 与小端序 PDO 帧。
> - **主从同源 `#![no_std]` 协议**：上位机 1 kHz 主站与 ~98.5 KB 裸机 STM32H750 / H723 固件共用同一套零堆分配编解码实现。
> - **仿真与真机无缝切换**：宿主机支持 `mock` 轻量仿真与 `firmware-sim`（真实 Rust 主站 <-> AX58100 SPI/CoE 栈 <-> STM32 从站引擎）全链路闭环；Linux 真机通过 `--mock false` 直连 `AF_PACKET` (`0x88A4`) 物理网口并自动应用 `SCHED_FIFO` / `mlockall`。
> - **多生态接入**：开箱提供 ROS 2（`custom_msgs` + `rclpy` 桥接 + C++ `rclcpp` 示例）、纯 Rust 电控（`aim-ctrl-core` + `robot-infantry`）、C ABI（`aim-ffi-c`）、Python `ctypes`（`aim-ffi-py`）与 CRC-32 二进制 IPC（`aim-bridge-ipc`）。

---

## 系统架构

```text
+---------------------------+        YAML (config.yaml)
|  apps/task-editor (Vue 3) | -------------------------------+
|  PDO 标尺 · SDO 十六进制  |                                |
+---------------------------+                                v
                                         +----------------------------------------+
+---------------------------+  127.0.0.1 | apps/ecat-daemon · ecat-cli · infantry |
|  bridges/aim-bridge-ros2  | <========> |  1 kHz RT 循环 · 看门狗 · Token 鉴权   |
|  custom_msgs (27 个 .msg) |   NDJSON   |  crates/aim-ctrl-core (PID/运动学/功控)|
|  rclpy 节点 · DDS 隔离    |            |  crates/aim-ecat-master (EcatMaster)   |
+---------------------------+            |  crates/aim-ecat-protocol (no_std)     |
                                         +-------------------+--------------------+
+---------------------------+     C ABI / Binary IPC         |
|  bridges/aim-ffi-c / py   | <------------------------------+
|  bridges/aim-bridge-ipc   |                                |
+---------------------------+                                |
                      +--------------------------------------+--------------------------------------+
                      |                                      |                                      |
                      v                                      v                                      v
        +---------------------------+          +---------------------------+          +---------------------------+
        |   MockBackend (轻量仿真)  |          |  firmware-sim (全栈闭环)  |          |  LinuxRawSocketLink (真机)|
        |   虚拟 H750 从站          |          |  aim-ax58100 + slave-core |          |  AF_PACKET 0x88A4 -> H7   |
        +---------------------------+          +---------------------------+          +---------------------------+
```

---

## 项目结构

### 目录树总览

```text
AIMEtherCAT-Rust/
├── Cargo.toml                          # Rust 工作区根配置（Edition 2024，Resolver 3）
├── AGENTS.md / CLAUDE.md               # 本地 127.0.0.1 生产部署与安全开发红线规范
├── configs/
│   └── topology/
│       ├── ax58100_bench.yaml          # 单从站桌面联调配置（DJI 电机 + 超核 IMU + DJI RC）
│       └── robot_full_example.yaml     # 大 PDO (0x04) 全外设机器人配置（5 任务）
├── crates/                             # 核心库层（L0 / L1 / L2）
│   ├── aim-ecat-protocol/              # [L0 no_std] PDO/SDO 线级协议、14 种任务编解码、YAML 解析校验器
│   ├── aim-ecat-master/                # [L1 主站]   EcatMaster、ETG.1000 RawNicBackend、MockBackend、RT 调度
│   └── aim-ctrl-core/                  # [L2 no_std] PID、滤波器、麦轮/全向轮运动学、超电功控、RobotHal
├── apps/                               # 可执行应用层
│   ├── ecat-cli/                       # 诊断 CLI（validate/dump-sdo/scan/monitor/jog/export-sii）
│   ├── ecat-daemon/                    # 1 kHz 实时主站守护进程（127.0.0.1 强制 Token 鉴权 NDJSON 服务）
│   ├── robot-infantry/                 # 纯 Rust 步兵电控闭环应用（FSM + 底盘 + 云台）
│   └── task-editor/                    # Vue 3 + TypeScript Web 拓扑配置台（127.0.0.1:4173 生产服务）
├── bridges/                            # 跨生态与多语言桥接层
│   ├── aim-bridge-ros2/                # ROS 2 路由协议库 + ros2/{custom_msgs, aim_ecat_ros2_bridge}
│   ├── aim-bridge-ipc/                 # 带 IEEE 802.3 CRC-32 校验的低时延 127.0.0.1 二进制 IPC
│   ├── aim-ffi-c/                      # 稳定 C ABI 动态库（cdylib）与头文件 include/aim_ecat.h
│   └── aim-ffi-py/                     # 零依赖 Python ctypes 封装包（aim_ecat_py）
├── firmware/                           # 纯 Rust 嵌入式从站固件栈（独立 ARM Cortex-M7F 交叉编译）
│   ├── aim-slave-core/                 # [no_std] 零堆/零 unsafe 从站运行时引擎、14 任务与板载 PID
│   ├── aim-ax58100/                    # [no_std] AX58100/ET1100 SPI PDI、ESM、CoE SDO、SII EEPROM 生成器
│   └── aim-h7-universal/               # Embassy STM32H750VB / STM32H723ZG 裸机固件工程
├── examples/                           # 跨语言调用示例
│   ├── cpp_ros2_pkg/                   # C++17 rclcpp ROS 2 联调节点示例
│   ├── cpp_ffi_demo/                   # C++17 直接链接 aim_ffi_c (aim_ecat.h) 示例
│   └── python_motor_test/              # Python ctypes 直接调用 Release aim_ffi_c 驱动电机测试脚本
└── docs/                               # 实战与协议文档
    ├── USER_GUIDE_zh.md                # 全链路实战操作教程（从零上手到真机部署）
    ├── ROS2_BRIDGE_zh.md               # ROS 2 桥接编译、DDS 网卡隔离与调试指南
    └── ax58100_pdo_map.md              # Universal Module SDO/PDO 握手与 14 种任务字节偏移规范
```

### 工作区模块一览

| 目录 | 层级 | 说明 |
| --- | --- | --- |
| [`crates/aim-ecat-protocol`](crates/aim-ecat-protocol) | L0 协议层 | `#![no_std]` 线级 PDO 帧（`UniversalRxPdo`/`UniversalTxPdo`、`ArgTransferFrame`）、小端序编解码（含 `f16`）、14 种官方任务编解码与 SDO 参数序列化，以及 `std` 下的 TaskEditor YAML 解析校验器。 |
| [`crates/aim-ecat-master`](crates/aim-ecat-master) | L1 主站层 | `DeviceRegistry`、`AimUniversalModule` 握手与热恢复状态机、`EcatMaster` 周期主站循环、`RawNicBackend`（ETG.1000 Linux `AF_PACKET` 真实网卡后端）、`MockBackend`、`Watchdog`、`DoubleBuffer`、`RtConfig`（Linux `SCHED_FIFO`/`mlockall`）。 |
| [`crates/aim-ctrl-core`](crates/aim-ctrl-core) | L2 电控核心 | 纯 `#![no_std]` 控制算法库：PID（抗积分饱和、圆周角最短路径）、一阶低通/斜坡限幅器、4 轮麦克纳姆/全向轮运动学、超电功率限制器与 `RobotHal`。 |
| [`apps/ecat-cli`](apps/ecat-cli) | 调试 CLI | 提供 `validate`、`dump-sdo`、`scan`、`monitor`、`jog`、`export-sii` 子命令（支持仿真与 Linux 真实网卡 `--mock false`）。 |
| [`apps/ecat-daemon`](apps/ecat-daemon) | 实时主站守护进程 | 1 kHz 实时 EtherCAT 主站循环 + 严格锁定 `127.0.0.1` 的强制 Token 鉴权 NDJSON 桥接服务（支持急停与看门狗自动归零）。 |
| [`apps/robot-infantry`](apps/robot-infantry) | 纯 Rust 步兵电控 | 基于 `aim-ecat-master` + `aim-ctrl-core` 的纯 Rust 步兵底盘/云台闭环控制与安全状态机示例。 |
| [`bridges/aim-bridge-ros2`](bridges/aim-bridge-ros2) | ROS 2 桥接层 | 14 任务 ROS 2 拓扑 Manifest 路由、`custom_msgs`（27 个 `.msg` 接口包）、`aim_ecat_ros2_bridge`（`rclpy` 节点）与 CycloneDDS / FastDDS 网卡隔离模板。 |
| [`bridges/aim-bridge-ipc`](bridges/aim-bridge-ipc) | 二进制 IPC 层 | 带 IEEE 802.3 CRC-32 校验与 `127.0.0.1` 环回限制的低时延二进制帧编解码通道。 |
| [`bridges/aim-ffi-c`](bridges/aim-ffi-c) / [`aim-ffi-py`](bridges/aim-ffi-py) | 多语言 FFI 层 | 稳定 C ABI（`cdylib` + `aim_ecat.h`）与零依赖 Python `ctypes` 绑定（`aim_ecat_py`），含 [`examples/`](examples) C++ ROS 2 / C++ FFI / Python 示例。 |
| [`apps/task-editor`](apps/task-editor) | Web 配置台 | 基于 Vue 3 + TypeScript 的轻量级 EtherCAT 拓扑配置器，支持 PDO 内存标尺、SDO 字节流高亮对照、实时冲突诊断与 YAML 双向导入导出。 |
| [`firmware/aim-slave-core`](firmware/aim-slave-core) | STM32 从站核心 | 纯 `#![no_std]`（零堆分配、零 `unsafe`）从站运行时引擎：逐字节参数握手、14 种任务动态实例化、大疆板载速度/单圈位置 PID、CAN/UART/I2C/DSHOT600 编解码与断线安全保护。 |
| [`firmware/aim-ax58100`](firmware/aim-ax58100) | AX58100 协议栈 | 纯 `#![no_std]` ASIX AX58100/ET1100 SPI PDI 驱动、ESM 状态机（INIT/PRE-OP/SAFE-OP/OP）、CoE Mailbox SDO 服务器与 ETG.1000 SII EEPROM 镜像生成器（含主机闭环仿真器）。 |
| [`firmware/aim-h7-universal`](firmware/aim-h7-universal) | STM32H7 固件 | 基于 `embassy-stm32` 的纯 Rust 裸机固件，通过 Cargo Feature 同时支持 STM32H750VB (480 MHz) 与 STM32H723ZG (550 MHz) 及标准/大 PDO 模式。 |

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

## 环境要求

| 组件 | 版本 / 要求 | 用途 |
| --- | --- | --- |
| Rust 工具链 | Edition `2024`，Cargo resolver `3` | 编译与测试全部上位机 crate、CLI、守护进程、FFI 与步兵电控 |
| Python 3 | `>= 3.9`（仅需标准库） | 运行 `aim-ffi-py` 绑定与 `ecat-daemon` 无 ROS 2 联调客户端 |
| Node.js | `>= 20`（CI 使用 Node 22） | 可选：本地构建并以 `127.0.0.1:4173` 启动 `apps/task-editor` |
| ROS 2 | Humble / Iron / Jazzy（`colcon`、`rclpy`/`rclcpp`） | 可选：编译并运行 `bridges/aim-bridge-ros2/ros2` 与 `examples/cpp_ros2_pkg` |
| Linux `setcap` | `cap_net_raw,cap_sys_nice,cap_ipc_lock` | 可选：Ubuntu 真机无 root 运行 `--mock false` 与 `SCHED_FIFO` 硬实时 |
| ARM 目标与 `probe-rs` | `thumbv7em-none-eabihf`、`probe-rs-tools` | 可选：交叉编译并烧录 `firmware/aim-h7-universal` |

---

## 操作使用教程

完整图文/场景操作指南请参阅 **[`docs/USER_GUIDE_zh.md`](docs/USER_GUIDE_zh.md)** 与 **[`docs/ROS2_BRIDGE_zh.md`](docs/ROS2_BRIDGE_zh.md)**，下方为按推荐联调顺序整理的 7 步快速上手流程：

### 步骤 1：编译与全量测试

```bash
# 1. 运行工作区全部 50 项单元测试与主从闭环集成测试
cargo test --workspace

# 2. 验证 4 个嵌入式/电控核心 crate 在严格 no_std 模式下编译通过
cargo check -p aim-ecat-protocol -p aim-ctrl-core -p aim-slave-core -p aim-ax58100 --no-default-features

# 3. 编译 Release 生产产物（ecat-cli、ecat-daemon、robot-infantry、aim_ffi_c 动态库）
cargo build --release --workspace
```

### 步骤 2：使用 Web 配置台（TaskEditor）生成 `config.yaml`

可直接访问在线版本 **[haoranyoung09-sys.github.io/AIMEtherCAT-Rust](https://haoranyoung09-sys.github.io/AIMEtherCAT-Rust/)**，或在本地以 `127.0.0.1:4173` 生产模式运行：

```bash
cd apps/task-editor
npm install
npm run restart:prod   # 自动执行测试 -> 构建 dist/ -> 127.0.0.1:4173 生产重启并健康检查
```

在页面中选择预设模板或添加从站（`H750` / `H750 Large PDO` / `HPM6E80`），填写硬件 SN 与任务参数，核对 PDO 字节标尺与 SDO Hex 后导出 `config.yaml`。

### 步骤 3：使用 `ecat-cli` 离线校验、闭环仿真与点动测试

> [!TIP]
> Windows 环境下将命令中的 `./target/release/ecat-cli` 替换为 `.\target\release\ecat-cli.exe`；首次联调建议先用 `--backend firmware-sim` 验证全链路 SDO/PDO/CAN 协议，再接入真实硬件。

```bash
# 校验 TaskEditor YAML（检查 sdo_len、PDO 越界与偏移重叠）
./target/release/ecat-cli --config configs/topology/ax58100_bench.yaml validate
./target/release/ecat-cli --config configs/topology/robot_full_example.yaml validate

# 导出编译后的 SDO arg_buf 十六进制字节流（逐字节核对下位机参数）
./target/release/ecat-cli --config configs/topology/ax58100_bench.yaml dump-sdo

# 扫描总线并读取从站序列号（0x1018:04）与固件版本（0x100A:00）
./target/release/ecat-cli scan

# 全栈闭环仿真：真实 Rust 主站 <-> AX58100 SPI/CoE 栈 <-> STM32 从站固件引擎
./target/release/ecat-cli --config configs/topology/robot_full_example.yaml --backend firmware-sim monitor -n 200

# 有界安全电机点动（限幅电流，结束后自动归零并退回 INIT）
./target/release/ecat-cli jog --slave 0 --task 0 --motor-idx 0 --value 500 --duration-ms 300

# 生成 512B ETG.1000 AX58100 SII EEPROM 烧录镜像（自动计算 CRC-8）
./target/release/ecat-cli export-sii --module h750-large --sn 1008601 --out ax58100_h750_large.bin
```

### 步骤 4：启动 `ecat-daemon` 并接入 ROS 2 联调

1. **启动实时主站守护进程**（严格绑定 `127.0.0.1:18750`，自动生成 256-bit 临时会话 Token 存入已被 `.gitignore` 忽略的 `.run/`）：

   ```bash
   ./target/release/ecat-daemon \
     --config configs/topology/ax58100_bench.yaml \
     --backend firmware-sim \
     --port 18750 \
     --ephemeral-token-file .run/ecat-daemon.token
   ```

2. **无 ROS 2 快速验证**（纯 Python 标准库客户端，Windows/Linux 通用）：

   ```bash
   python bridges/aim-bridge-ros2/ros2/aim_ecat_ros2_bridge/aim_ecat_ros2_bridge/client.py \
     --port 18750 \
     --token-file .run/ecat-daemon.token \
     --hz 50 \
     --samples 8 \
     --jog-topic /ecat/sn4587574/app1/write \
     --jog-cmd 800
   ```

3. **在 Ubuntu + ROS 2 中编译并启动桥接节点**（支持 Humble / Iron / Jazzy）：

   ```bash
   source /opt/ros/$ROS_DISTRO/setup.bash
   cd bridges/aim-bridge-ros2/ros2
   colcon build --symlink-install
   source install/setup.bash

   # 隔离 DDS 流量，避免广播包干扰 EtherCAT 网口（CycloneDDS 示例）
   export RMW_IMPLEMENTATION=rmw_cyclonedds_cpp
   export CYCLONEDDS_URI="file://$(pwd)/aim_ecat_ros2_bridge/config/cyclonedds_isolated.xml"

   # 启动 ROS 2 桥接节点（自动按 YAML 创建所有 Pub/Sub 与 /ecat/emergency_stop 急停服务）
   ros2 launch aim_ecat_ros2_bridge ecat_bridge.launch.py \
     daemon_port:=18750 \
     token_file:=/absolute/path/to/.run/ecat-daemon.token \
     telemetry_hz:=200
   ```

   常用 ROS 2 调试命令：
   ```bash
   ros2 topic list
   ros2 topic echo /ecat/sn4587574/app1/read
   ros2 topic pub -r 50 /ecat/sn4587574/app1/write custom_msgs/msg/WriteDJIMotor \
     "{enable: [1, 0, 0, 0], cmd: [500, 0, 0, 0]}"
   ros2 service call /ecat/emergency_stop std_srvs/srv/Trigger "{}"
   ```

### 步骤 5：Linux 物理网口真机模式（`--mock false`）

> [!IMPORTANT]
> Linux 真机直连物理网口使用 `AF_PACKET` (`0x88A4`) 原始套接字与 `SCHED_FIFO` 实时调度，请通过 `setcap` 授予能力（无需 `root` 运行），并务必配合 `cyclonedds_isolated.xml` / `fastdds_isolated.xml` 防止 ROS 2 DDS 广播包干扰 EtherCAT 网口。

```bash
sudo setcap 'cap_net_raw,cap_sys_nice,cap_ipc_lock+ep' ./target/release/ecat-cli
sudo setcap 'cap_net_raw,cap_sys_nice,cap_ipc_lock+ep' ./target/release/ecat-daemon

# 扫描并监控真实 EtherCAT 总线
./target/release/ecat-cli --config configs/topology/ax58100_bench.yaml -i enp2s0 --mock false scan
./target/release/ecat-cli --config configs/topology/ax58100_bench.yaml -i enp2s0 --mock false monitor -n 500

# 以真机模式启动 ROS 2 守护进程
./target/release/ecat-daemon \
  --config configs/topology/ax58100_bench.yaml \
  -i enp2s0 \
  --mock false \
  --port 18750 \
  --ephemeral-token-file .run/ecat-daemon.token
```

### 步骤 6：运行纯 Rust 步兵电控（`robot-infantry`）

不依赖 ROS 2，直接以 1 kHz 运行安全状态机（`SafeOff`/`Idle`/`ManualChassisFollow`/`SpinTop`/`Fault`）、麦轮运动学、超电功控与云台串级 PID：

```bash
# 桌面仿真演示（自动开启模拟遥控器推进）
./target/release/robot-infantry --config configs/topology/ax58100_bench.yaml --cycles 200 --demo-drive

# Linux 真机部署
./target/release/robot-infantry --config configs/topology/robot_full_example.yaml -i enp2s0 --mock false --cycles 0
```

### 步骤 7：Python (`aim-ffi-py`) 与 C++ (`aim-ffi-c`) 调用

```bash
# 1. Python 零依赖 ctypes 直接加载 Release 编译的 aim_ffi_c 动态库运行电机闭环测试
python examples/python_motor_test/test_motor_ffi.py

# 2. C++17 链接 aim_ffi_c 示例（头文件位于 bridges/aim-ffi-c/include/aim_ecat.h）
cmake -S examples/cpp_ffi_demo -B examples/cpp_ffi_demo/build
cmake --build examples/cpp_ffi_demo/build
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

## 文档与示例索引

| 文档 / 文件 | 说明 |
| --- | --- |
| [`docs/USER_GUIDE_zh.md`](docs/USER_GUIDE_zh.md) | 完整实战操作教程：项目结构、TaskEditor、CLI、ROS 2、真机网卡、步兵电控、C++/Python FFI、STM32 固件与 FAQ。 |
| [`docs/ROS2_BRIDGE_zh.md`](docs/ROS2_BRIDGE_zh.md) | ROS 2 桥接专项教程：`ecat-daemon` 鉴权启动、`custom_msgs` 编译、CycloneDDS / FastDDS 网卡隔离与 `ros2` 命令示例。 |
| [`docs/ax58100_pdo_map.md`](docs/ax58100_pdo_map.md) | AIMEtherCAT Universal Module SDO/PDO 握手状态机与 14 种任务字节偏移规范。 |
| [`firmware/aim-h7-universal/README.md`](firmware/aim-h7-universal/README.md) | 纯 Rust STM32H750 / H723 + AX58100 固件构建矩阵、默认引脚定义与 `probe-rs` 烧录指南。 |
| [`configs/topology/ax58100_bench.yaml`](configs/topology/ax58100_bench.yaml) | 单从站桌面联调配置（大疆电机 + 超核 IMU + DJI RC）。 |
| [`configs/topology/robot_full_example.yaml`](configs/topology/robot_full_example.yaml) | 多任务大 PDO（`0x04`）机器人配置（DJI RC + DM MIT + LK 广播 4 电机 + 超电 + 超核 IMU）。 |

---

## 安全与运行规范

### 网络与鉴权边界

> [!CAUTION]
> - **严格锁定 `127.0.0.1`**：`ecat-daemon`（`127.0.0.1:18750`）、`aim-bridge-ipc` 与 `apps/task-editor` 生产服务（`127.0.0.1:4173`）严禁监听 `0.0.0.0` 或 `::`，严禁将 dev 开发服务器暴露至公网或内网穿透端口。
> - **强制控制鉴权**：`ecat-daemon` 强制要求至少 16 字符会话密钥（或使用 `--ephemeral-token-file` 生成 256-bit OS 熵临时密钥存入 `.run/`），常量时间校验，严禁硬编码或提交密钥至 Git。

### 实车硬件安全

> [!WARNING]
> 上层节点断连、看门狗超时或调用 `/ecat/emergency_stop` 时，主站会立即将所有执行器输出安全置零；首次上电联调请务必架空机器人轮组/云台，并开启 DDS 网卡隔离避免丢帧抖动。

---

## 开发路线

- [x] **第一阶段 — 协议栈、主站、CLI 与 Web 配置台**：`#![no_std]` 线级协议、14 种官方任务编解码、TaskEditor YAML 兼容、`EcatMaster` 容错恢复、`ecat-cli` 与 Vue 3 TaskEditor。
- [x] **第一阶段扩展 — 纯 Rust STM32H7 + AX58100 从站固件栈**：`aim-slave-core`、`aim-ax58100`（SPI PDI / CoE / SII）、`aim-h7-universal` Embassy 固件（H750VB & H723ZG）及宿主机全闭环仿真。
- [x] **第二阶段 — ROS 2 桥接与实时守护进程**：1 kHz `ecat-daemon`、`127.0.0.1` Token 鉴权 NDJSON 桥接、`custom_msgs`（27 个 `.msg`）、`aim_ecat_ros2_bridge` 与 DDS 网卡隔离模板。
- [x] **第二阶段扩展 — Linux 真机网卡与硬实时调度**：纯 Rust ETG.1000 `RawNicBackend`（Linux `AF_PACKET` `0x88A4` 原始套接字）与 `SCHED_FIFO` / `sched_setaffinity` / `mlockall` 绑定（`--mock false`）。
- [x] **第三阶段 — 纯 Rust 电控与多语言扩展**：`#![no_std]` `aim-ctrl-core`、`robot-infantry` 步兵电控、CRC-32 `aim-bridge-ipc`、`aim-ffi-c` C ABI、`aim-ffi-py` Python `ctypes` 及 `examples/` 跨语言示例。

---

## 开源协议

本项目基于 **GNU Lesser General Public License v2.1 (LGPL-2.1)** 开源，详情请见 [LICENSE](LICENSE)。

协议帧布局、任务 ID 与 YAML 配置格式严格对齐上游 [AIMEtherCAT](https://github.com/AIMEtherCAT/) 生态。
