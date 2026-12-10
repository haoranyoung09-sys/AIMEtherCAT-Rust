# AIMEtherCAT-Rust

[English](README.md) | [简体中文](README_zh.md)

面向 **AIM Robotics** 的 Rust EtherCAT 主站与协议栈，针对 **STM32H750 + AX58100** 从站设计，支持 1 kHz 周期性 PDO 数据交换、CAN-over-EtherCAT 外设编解码与机器人控制。

---

## 架构与工作区结构

工作区按开发阶段采用分层架构（详见 [`Cargo.toml`](Cargo.toml)）：

### 第一阶段 — 协议层、主站驱动与调试 CLI（已启用）

| Crate / 应用 | 层级 | 说明 |
| --- | --- | --- |
| [`crates/aim-ecat-protocol`](crates/aim-ecat-protocol) | **L0 协议层** | 兼容 `#![no_std]` 的 PDO 内存布局（`SlaveRxPdo` 100 字节 / `SlaveTxPdo` 104 字节 / `CanSlot` 12 字节）、YAML 拓扑配置解析（`TopologyConfig`），以及大疆电机（`M3508` / `GM6020` / `M2006`）、达妙电机、IMU 和遥控器（`DR16` / `SBUS`）帧编解码。 |
| [`crates/aim-ecat-master`](crates/aim-ecat-master) | **L1 主站层** | `EcatMaster` 状态机与周期 PDO 收发循环、`TransportBackend` 抽象与 `MockBackend` 环回后端（预留 `ethercrab` 真实网卡后端）、`Watchdog` 超时自动置零力矩急停、`DoubleBuffer` 双缓冲状态隔离，以及用于 Linux 实时调度（`SCHED_FIFO`）和周期抖动统计的 `RtConfig` / `JitterStats`。 |
| [`apps/ecat-cli`](apps/ecat-cli) | **调试 CLI** | 硬件联调与诊断命令行工具，提供 `scan`、`monitor`、`jog` 子命令。 |

### 第二、三阶段 — 桥接、电控与多语言示例（规划 / 脚手架）

- `crates/aim-ctrl-core` — 核心控制与 HAL 抽象
- `apps/robot-infantry`、`apps/ecat-daemon` — 机器人应用与守护进程
- `bridges/` — `aim-bridge-ros2`、`aim-bridge-ipc`、`aim-ffi-c`、`aim-ffi-py`
- `examples/` — `cpp_ffi_demo`、`cpp_ros2_pkg`、`python_motor_test`

### 配置与文档

- [`configs/topology/ax58100_bench.yaml`](configs/topology/ax58100_bench.yaml) — 1 kHz 单从站桌面联调拓扑配置示例
- [`docs/ax58100_pdo_map.md`](docs/ax58100_pdo_map.md) — STM32H750 + AX58100 EtherCAT PDO 字节偏移协议对照表

---

## 快速开始

### 环境要求

- [Rust](https://www.rust-lang.org/tools/install) 工具链（Edition `2024`，Cargo resolver `3`）

### 编译与测试

```bash
cargo test
```

### 运行 `ecat-cli`（Mock 环回模式）

`ecat-cli` 默认开启 `--mock` 环回模式，无需真实 EtherCAT 硬件即可在主机上测试 1 kHz 周期性 PDO 收发流程：

```bash
# 扫描拓扑配置 / Mock 总线
cargo run -p ecat-cli -- scan

# 以 1 kHz 运行周期性 PDO 监控（1000 个周期）
cargo run -p ecat-cli -- monitor -n 1000

# 点动测试：从站 0、CAN 总线 0、0 号电机（电流限制在 [-3000, 3000]）
cargo run -p ecat-cli -- jog --slave 0 --bus 0 --motor-idx 0 --current 500 --duration-ms 500
```

可通过 `--config` 指定自定义拓扑 YAML 文件：

```bash
cargo run -p ecat-cli -- --config configs/topology/ax58100_bench.yaml scan
```

---

## 开源协议

详情请见 [LICENSE](LICENSE)。
