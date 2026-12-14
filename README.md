<div align="center">

# AIMEtherCAT-Rust

**End-to-End Pure-Rust EtherCAT Master, Protocol Stack, STM32H7/AX58100 Slave Firmware, ROS 2 Bridge & Web TaskEditor**

Wire-compatible with the official [AIMEtherCAT](https://github.com/AIMEtherCAT/) EcatV2 ecosystem (`EcatV2_Master`, `EcatV2_AX58100_H750_Universal`, `EcatV2_AX58100_H723_Universal`, `TaskEditor`)

[![Rust](https://img.shields.io/badge/Rust-Edition_2024-DEA584?style=flat-square&logo=rust&logoColor=white)](https://www.rust-lang.org/)
[![no_std](https://img.shields.io/badge/Core-no__std_Ready-2E7D32?style=flat-square)](#workspace-layout)
[![MCU](https://img.shields.io/badge/MCU-STM32H750_%7C_H723_+_AX58100-03234B?style=flat-square&logo=stmicroelectronics&logoColor=white)](firmware/aim-h7-universal/README.md)
[![ROS 2](https://img.shields.io/badge/ROS_2-Humble_%7C_Iron_%7C_Jazzy-22314E?style=flat-square&logo=ros&logoColor=white)](docs/ROS2_BRIDGE_zh.md)
[![CI](https://github.com/haoranyoung09-sys/AIMEtherCAT-Rust/actions/workflows/ci-rust.yml/badge.svg)](https://github.com/haoranyoung09-sys/AIMEtherCAT-Rust/actions/workflows/ci-rust.yml)
[![License](https://img.shields.io/badge/License-LGPL--2.1-blue?style=flat-square)](LICENSE)

English | [简体中文](README_zh.md)

[Architecture](#architecture) · [Key Features](#key-features) · [Task Codecs](#supported-task-codecs) · [Quick Start](#quick-start) · [STM32 Firmware](#stm32h7-firmware) · [ROS 2 Bridge](#3-real-time-daemon--ros-2-bridge) · [Roadmap](#roadmap)

Online Web Workbench: **[TaskEditor on GitHub Pages](https://haoranyoung09-sys.github.io/AIMEtherCAT-Rust/)**

</div>

---

## Overview

**AIMEtherCAT-Rust** is a full-stack Rust implementation of the [AIMEtherCAT](https://github.com/AIMEtherCAT/) robotics EtherCAT ecosystem. Built around a single `#![no_std]` protocol crate (`aim-ecat-protocol`), it unifies the host EtherCAT master, diagnostic CLI, real-time ROS 2 daemon, browser-based TaskEditor, and bare-metal STM32H7 + AX58100 slave firmware without relying on C glue code or closed-source Beckhoff SSC stacks.

> **Highlights**
> - **Byte-for-byte EcatV2 compatibility**: Parses unmodified `TaskEditor` YAML files and compiles identical SDO `arg_buf` payloads and little-endian PDO frames.
> - **Single-source protocol across host and MCU**: The exact same `#![no_std]` codecs power both the 1 kHz host master and the ~98.5 KB bare-metal STM32H750 / H723 slave firmware.
> - **Hardware-free closed-loop verification**: Run full Master <-> AX58100 SPI/CoE <-> STM32 slave loopback simulations directly on your workstation before flashing hardware.

---

## Architecture

```text
+---------------------------+        YAML (config.yaml)
|  apps/task-editor (Vue 3) | ----------------------------+
|  PDO ruler · SDO hex view |                             |
+---------------------------+                             v
                                        +--------------------------------------+
+---------------------------+  127.0.0.1| apps/ecat-daemon  /  apps/ecat-cli   |
|  bridges/aim-bridge-ros2  | <=======> |  1 kHz RT Loop · Watchdog · TokenAuth|
|  custom_msgs (27 .msg)    |  NDJSON   |  crates/aim-ecat-master (EcatMaster) |
|  rclpy bridge · DDS isol. |           |  crates/aim-ecat-protocol (no_std)   |
+---------------------------+           +------------------+-------------------+
                                                           |
                     +-------------------------------------+-------------------------------------+
                     |                                     |                                     |
                     v                                     v                                     v
       +---------------------------+         +---------------------------+         +---------------------------+
       |   MockBackend (Host Sim)  |         |  firmware-sim (Loopback)  |         |  STM32H750/H723 + AX58100 |
       |   Virtual H750 slave      |         |  aim-ax58100 + slave-core |         |  firmware/aim-h7-universal|
       +---------------------------+         +---------------------------+         +---------------------------+
```

---

## Key Features

- **100% TaskEditor YAML Compatibility**: Directly parses unmodified `config.yaml` files exported by [AIMEtherCAT/TaskEditor](https://github.com/AIMEtherCAT/TaskEditor) (including `!uint8_t`, `!uint16_t`, `!uint32_t`, `!float`, `!std::string` tags), validates `sdo_len`, checks PDO bounds and overlaps, and generates byte-exact SDO `arg_buf` payloads.
- **Universal Module Wire Protocol (`#![no_std]`)**: Supports `H750UniversalModule` (`0x03`, 80/80 B), `H750UniversalModule Large PDO V.` (`0x04`, 80/112 B), and `HPM6E80UniversalModule` (`0x05`, 80/80 B), including CoE SDO `0x1018:04` (SN), `0x100A:00` (SW rev), `0x8000:00` (`sdo_len`), byte-by-byte PDO argument handshake (`send_arg`), and `master_status`/`slave_status` RTT ping-pong measurement.
- **All 14 Official Task Codecs (`#![no_std]`)**: Complete zero-allocation encoders/decoders for motors, RC receivers, IMUs, depth/power sensors, super-capacitors, DSHOT600, and PWM/servo boards.
- **Fault Tolerance & Dual Simulation**: Provides `DeviceRegistry`, `Watchdog`, `ConnectionLostAction` (`KeepLast` / `ResetToDefault`), output backup/restore, hot-reconnect argument retransmission, mismatched-SN board rejection, lightweight `MockBackend`, and full `firmware-sim` STM32 + AX58100 loopback verification.
- **Pure-Rust STM32H7 + AX58100 Firmware**: Built on `embassy-stm32`, `aim-slave-core` (zero heap, zero `unsafe`), and `aim-ax58100` (SPI PDI driver, ESM state machine, CoE Mailbox SDO server, and ETG.1000 SII EEPROM binary generator). Supports both **STM32H750VB (480 MHz)** and **STM32H723ZG (550 MHz)** via Cargo features.
- **Real-Time ROS 2 Bridge & Web Workbench**: `ecat-daemon` isolates the 1 kHz EtherCAT loop from DDS jitter behind a `127.0.0.1`-only token-authenticated NDJSON bridge; `apps/task-editor` provides a lightweight Vue 3 + TypeScript workbench with live PDO byte rulers, SDO hex inspection, and conflict diagnostics.

---

## Supported Task Codecs

All 14 official AIMEtherCAT task types are implemented in `#![no_std]` under [`crates/aim-ecat-protocol`](crates/aim-ecat-protocol):

| Type ID | Task Name | Category | TxPDO (Read) | RxPDO (Write) | Highlights |
| --- | --- | --- | --- | --- | --- |
| `0x01` | `DJIRC` | RC Receiver | 19 B | 0 B | DJI DBUS / DR16 channels, switches, mouse & keyboard |
| `0x02` | `LK_MOTOR` | Actuator | 8 B / 32 B | 3–8 B | LkTech motors, all 8 single-motor and 4-motor broadcast modes |
| `0x03` | `HIPNUC_IMU` | Sensor | 21 B | 0 B | HIPNUC CAN HI92 quaternion, accelerometer & gyroscope |
| `0x04` | `DSHOT` | PWM / ESC | 0 B | 8 B | 4-channel DSHOT600 (`4 × u16`) |
| `0x05` | `DJI_MOTOR` | Actuator | `9 × N` B | `3 × N` B | DJI motors with Current / Speed / Single-turn Position onboard PID |
| `0x06` | `ONBOARD_PWM` | PWM / ESC | 0 B | 8 B | 4-channel onboard timer PWM (`4 × u16`) |
| `0x07` | `EXTERNAL_PWM` | PWM / ESC | 0 B | `2 × ch` B | External 16-channel UART servo board PWM |
| `0x08` | `MS5837_30BA` | Sensor | 9 B | 0 B | I2C depth / pressure / temperature sensor |
| `0x0A` | `PMU_CAN` | Power | 7 B | 0 B | UAVCAN CAN PMU with IEEE-754 `f16` telemetry |
| `0x0B` | `SBUSRC` | RC Receiver | 24 B | 0 B | 16-channel SBUS receiver + status flags |
| `0x0C` | `DM_MOTOR` | Actuator | 9 B | 9 B / 5 B | Damiao motors (MIT, Position+Speed, Speed modes) |
| `0x0D` | `SUPER_CAP` | Power | 7 B | 4 B | Super-capacitor power limit & telemetry exchange |
| `0x0E` | `VT13_RC` | RC Receiver | 18 B | 0 B | DJI VT13 video-link remote controller |
| `0x0F` | `DD_MOTOR` | Actuator | `9 × N` B | `3 × N` B | Direct Drive Tech (DD) motors |

---

## Workspace Layout

| Path | Layer | Description |
| --- | --- | --- |
| [`crates/aim-ecat-protocol`](crates/aim-ecat-protocol) | L0 Protocol | `#![no_std]` wire PDO layouts (`UniversalRxPdo`/`UniversalTxPdo`, `ArgTransferFrame`), little-endian I/O (`f16`), all 14 task codecs & SDO serializers, plus `std` TaskEditor YAML parser/validator. |
| [`crates/aim-ecat-master`](crates/aim-ecat-master) | L1 Master | `DeviceRegistry`, `AimUniversalModule` handshake/recovery state machine, `EcatMaster` cyclic coordinator, `TransportBackend` + `MockBackend`, `Watchdog`, `DoubleBuffer`, `RtConfig`, `JitterStats`, `LatencyStats`. |
| [`apps/ecat-cli`](apps/ecat-cli) | Diagnostic CLI | `validate`, `dump-sdo`, `scan`, `monitor`, `jog`, and `export-sii` subcommands for config verification, hardware bring-up, and firmware-in-the-loop testing. |
| [`apps/ecat-daemon`](apps/ecat-daemon) | Real-Time Daemon | 1 kHz real-time EtherCAT master daemon exposing a `127.0.0.1`-only, mandatory token-authenticated NDJSON bridge with emergency stop and watchdog zeroing. |
| [`bridges/aim-bridge-ros2`](bridges/aim-bridge-ros2) | ROS 2 Bridge | Topology manifest topic router, `custom_msgs` (27 `.msg` definitions), `aim_ecat_ros2_bridge` (`rclpy` node), and CycloneDDS / FastDDS NIC isolation templates. |
| [`apps/task-editor`](apps/task-editor) | Web Workbench | Vue 3 + TypeScript EtherCAT topology configurator with interactive PDO memory rulers, live SDO hex viewer, conflict diagnostics, and bidirectional YAML import/export. |
| [`firmware/aim-slave-core`](firmware/aim-slave-core) | Slave Core | Pure `#![no_std]` (zero heap, zero `unsafe`) slave runtime engine: byte-by-byte argument handshake, 14-task dynamic dispatch, DJI onboard PID, CAN/UART/I2C/DSHOT600 codecs, and fail-safe disconnect protection. |
| [`firmware/aim-ax58100`](firmware/aim-ax58100) | AX58100 Stack | Pure `#![no_std]` ASIX AX58100/ET1100 SPI PDI driver, EtherCAT State Machine (INIT/PRE-OP/SAFE-OP/OP), CoE Mailbox SDO server, ETG.1000 SII EEPROM generator, and host loopback simulator. |
| [`firmware/aim-h7-universal`](firmware/aim-h7-universal) | STM32H7 Firmware | Standalone `embassy-stm32` bare-metal firmware supporting STM32H750VB (480 MHz) and STM32H723ZG (550 MHz) in both standard and Large PDO modes. |

---

## System Requirements

| Component | Version / Requirement | Needed For |
| --- | --- | --- |
| Rust Toolchain | Edition `2024`, Cargo resolver `3` | All host crates, CLI, daemon, and loopback tests |
| ARM Target & `probe-rs` | `thumbv7em-none-eabihf`, `probe-rs-tools` | Optional: cross-compiling & flashing `firmware/aim-h7-universal` |
| Node.js | `>= 20` (CI uses Node 22) | Optional: building and serving `apps/task-editor` locally |
| ROS 2 & Python 3 | Humble / Iron / Jazzy (`colcon`, `rclpy`) | Optional: running `bridges/aim-bridge-ros2` (Python stdlib client works standalone) |

---

## Quick Start

### 1. Build & Test

```bash
# Run all workspace unit tests and Master <-> STM32/AX58100 closed-loop integration tests
cargo test --workspace

# Verify L0 protocol and firmware core compile in strict bare-metal no_std mode
cargo check -p aim-ecat-protocol -p aim-slave-core -p aim-ax58100 --no-default-features

# Build optimized release binaries (ecat-cli, ecat-daemon)
cargo build --release --workspace
```

### 2. Diagnostic CLI (`ecat-cli`)

```bash
# Validate TaskEditor YAML configs (SDO length, PDO bounds & overlap checks)
./target/release/ecat-cli --config configs/topology/ax58100_bench.yaml validate
./target/release/ecat-cli --config configs/topology/robot_full_example.yaml validate

# Dump exact compiled SDO arg_buf hex bytes for firmware cross-checking
./target/release/ecat-cli --config configs/topology/ax58100_bench.yaml dump-sdo

# Scan bus and read SN (0x1018:04) & SW rev (0x100A:00)
./target/release/ecat-cli scan

# Run SDO handshake + 1 kHz cyclic monitor on virtual MockBackend
./target/release/ecat-cli --config configs/topology/robot_full_example.yaml monitor -n 500

# Run full Master <-> pure-Rust STM32 slave + AX58100 SPI/CoE loopback simulation
./target/release/ecat-cli --config configs/topology/robot_full_example.yaml --backend firmware-sim monitor -n 200

# Safely jog task 0 (motor slot 0) with bounded output and guaranteed zero-stop
./target/release/ecat-cli jog --slave 0 --task 0 --motor-idx 0 --value 500 --duration-ms 300

# Export a ready-to-flash 512-byte ETG.1000 AX58100 SII EEPROM image (with valid CRC-8)
./target/release/ecat-cli export-sii --module h750-large --sn 1008601 --out ax58100_h750_large.bin
```

### 3. Real-Time Daemon & ROS 2 Bridge

Start the release `ecat-daemon` bound strictly to `127.0.0.1` with an ephemeral 256-bit session token:

```bash
./target/release/ecat-daemon \
  --config configs/topology/robot_full_example.yaml \
  --backend firmware-sim \
  --port 18750 \
  --ephemeral-token-file .run/ecat-daemon.token
```

Verify authentication, telemetry streaming, and bounded motor jogging without installing ROS 2 (Python standard library only):

```bash
python bridges/aim-bridge-ros2/ros2/aim_ecat_ros2_bridge/aim_ecat_ros2_bridge/client.py \
  --port 18750 \
  --token-file .run/ecat-daemon.token \
  --hz 50 \
  --samples 5 \
  --jog-topic /ecat/sn4587574/app1/write \
  --jog-cmd 800
```

To build and launch the ROS 2 node (`custom_msgs` + `aim_ecat_ros2_bridge`) with DDS NIC isolation, see [`docs/ROS2_BRIDGE_zh.md`](docs/ROS2_BRIDGE_zh.md).

### 4. Web TaskEditor

Use the hosted version directly at **[haoranyoung09-sys.github.io/AIMEtherCAT-Rust](https://haoranyoung09-sys.github.io/AIMEtherCAT-Rust/)**, or build and serve the production bundle locally on `127.0.0.1:4173`:

```bash
cd apps/task-editor
npm install
npm run start
# Or run tests, rebuild dist/, and restart the local production server in one step:
npm run restart:prod
```

---

## STM32H7 Firmware

`firmware/aim-h7-universal` is a standalone bare-metal Cortex-M7F crate excluded from the host workspace so it cross-compiles cleanly with `thumbv7em-none-eabihf`.

| Target Variant | Build Command (`firmware/aim-h7-universal`) | Measured Flash / DTCM RAM | Spec |
| --- | --- | --- | --- |
| **STM32H750VB (Standard)** | `cargo build --release` | **98.52 KB** / 128 KB · **17.02 KB** / 128 KB | 480 MHz, `ProductCode = 0x03` (80 B / 80 B) |
| **STM32H750VB (Large PDO)** | `cargo build --release --features large-pdo` | **98.53 KB** / 128 KB · **17.02 KB** / 128 KB | 480 MHz, `ProductCode = 0x04` (80 B / 112 B) |
| **STM32H723ZG (Standard)** | `cargo build --release --no-default-features --features h723` | **98.78 KB** / 1024 KB · **17.02 KB** / 128 KB | 550 MHz, `ProductCode = 0x03` (80 B / 80 B) |
| **STM32H723ZG (Large PDO)** | `cargo build --release --no-default-features --features h723,large-pdo` | **98.79 KB** / 1024 KB · **17.02 KB** / 128 KB | 550 MHz, `ProductCode = 0x04` (80 B / 112 B) |

```bash
rustup target add thumbv7em-none-eabihf
cargo install probe-rs-tools

cd firmware/aim-h7-universal
cargo run --release
```

Full pin mappings (SPI1, FDCAN1/2, USART1/3, TIM1, I2C1, IWDG1) and flashing instructions are documented in [`firmware/aim-h7-universal/README.md`](firmware/aim-h7-universal/README.md).

---

## Documentation & Example Configs

| Document / File | Description |
| --- | --- |
| [`docs/USER_GUIDE_zh.md`](docs/USER_GUIDE_zh.md) | Hands-on operational guide (简体中文): setup, Web TaskEditor workflow, `ecat-cli` walkthroughs, YAML authoring, Rust API integration, and FAQ. |
| [`docs/ROS2_BRIDGE_zh.md`](docs/ROS2_BRIDGE_zh.md) | ROS 2 integration guide (简体中文): authenticated `ecat-daemon` startup, `colcon` build, CycloneDDS / FastDDS NIC isolation, and `ros2 topic/service` examples. |
| [`docs/ax58100_pdo_map.md`](docs/ax58100_pdo_map.md) | Complete AIMEtherCAT Universal Module SDO/PDO handshake protocol and 14-task byte-offset specification. |
| [`firmware/aim-h7-universal/README.md`](firmware/aim-h7-universal/README.md) | Pure-Rust STM32H750 / H723 + AX58100 firmware build matrix, default PCB pinout, and `probe-rs` flashing guide. |
| [`configs/topology/ax58100_bench.yaml`](configs/topology/ax58100_bench.yaml) | Single-slave H750 bench configuration (DJI Motor + HIPNUC IMU + DJI RC). |
| [`configs/topology/robot_full_example.yaml`](configs/topology/robot_full_example.yaml) | Multi-task Large PDO (`0x04`) robot configuration (DJI RC + DM MIT + LK 4-motor broadcast + SuperCap + HIPNUC IMU). |

---

## Security & Operational Notes

- **Loopback-Only Services**: Both `ecat-daemon` (`127.0.0.1:18750`) and `apps/task-editor` (`127.0.0.1:4173`) strictly bind to `127.0.0.1`. Never expose development servers or unauthenticated control endpoints on `0.0.0.0`.
- **Mandatory Control Authentication**: `ecat-daemon` enforces a session token (minimum 16 characters, or 256-bit OS-entropy ephemeral token stored under git-ignored `.run/`). Never hardcode tokens or commit `.env` / `.run/` files.
- **Hardware Fail-Safe**: Watchdog timeout or ROS 2 client disconnect automatically zeroes actuator outputs according to each task's `ConnectionLostAction`. Always isolate ROS 2 DDS traffic away from the physical EtherCAT NIC using the provided CycloneDDS / FastDDS profiles.
- **Physical NIC Transport**: Real NIC EtherCAT transport (`--mock false`) is abstracted behind `aim_ecat_master::TransportBackend` and ready for a Linux raw-socket (`ethercrab` / SOEM) adapter; current binaries ship with `mock` and full `firmware-sim` backends enabled out of the box.

---

## Roadmap

- [x] **Phase 1 — Protocol, Master, CLI & Web Workbench**: `#![no_std]` protocol stack, 14 official task codecs, TaskEditor YAML parity, `EcatMaster` fault recovery, `ecat-cli`, and Vue 3 TaskEditor.
- [x] **Phase 1.5 — Pure-Rust STM32H7 + AX58100 Slave Stack**: `aim-slave-core`, `aim-ax58100` SPI PDI/CoE/SII stack, `aim-h7-universal` Embassy firmware for H750VB & H723ZG, and host closed-loop simulation.
- [x] **Phase 2 — ROS 2 Bridge & Real-Time Daemon**: 1 kHz `ecat-daemon` with `127.0.0.1` token-authenticated NDJSON bridge, `custom_msgs` (27 `.msg`), `aim_ecat_ros2_bridge`, and DDS NIC isolation templates.
- [ ] **Phase 2.5 — Linux Real-NIC Backend**: `TransportBackend` integration using `ethercrab` / SOEM with `SCHED_FIFO` RT tuning on Linux (`--mock false`).
- [ ] **Phase 3 — Pure-Rust Control & Multi-Language Bindings**: `aim-ctrl-core`, IPC shared-memory bridge, and C / Python FFI bindings.

---

## License

Licensed under the **GNU Lesser General Public License v2.1 (LGPL-2.1)**. See [LICENSE](LICENSE) for details.

Protocol layouts, task IDs, and YAML schema are aligned with the upstream [AIMEtherCAT](https://github.com/AIMEtherCAT/) project.
