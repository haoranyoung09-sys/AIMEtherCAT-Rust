<div align="center">

# AIMEtherCAT-Rust

**End-to-End Pure-Rust EtherCAT Master, Protocol Stack, Control Core, STM32H7/AX58100 Slave Firmware, ROS 2 Bridge & Web TaskEditor**

Wire-compatible with the official [AIMEtherCAT](https://github.com/AIMEtherCAT/) EcatV2 ecosystem (`EcatV2_Master`, `EcatV2_AX58100_H750_Universal`, `EcatV2_AX58100_H723_Universal`, `TaskEditor`)

[![Rust](https://img.shields.io/badge/Rust-Edition_2024-DEA584?style=flat-square&logo=rust&logoColor=white)](https://www.rust-lang.org/)
[![no_std](https://img.shields.io/badge/Core-no__std_Ready-2E7D32?style=flat-square)](#project-structure)
[![MCU](https://img.shields.io/badge/MCU-STM32H750_%7C_H723_+_AX58100-03234B?style=flat-square&logo=stmicroelectronics&logoColor=white)](firmware/aim-h7-universal/README.md)
[![ROS 2](https://img.shields.io/badge/ROS_2-Humble_%7C_Iron_%7C_Jazzy-22314E?style=flat-square&logo=ros&logoColor=white)](docs/ROS2_BRIDGE_zh.md)
[![CI](https://github.com/haoranyoung09-sys/AIMEtherCAT-Rust/actions/workflows/ci-rust.yml/badge.svg)](https://github.com/haoranyoung09-sys/AIMEtherCAT-Rust/actions/workflows/ci-rust.yml)
[![License](https://img.shields.io/badge/License-LGPL--2.1-blue?style=flat-square)](LICENSE)

English | [简体中文](README_zh.md)

[Architecture](#architecture) · [Project Structure](#project-structure) · [Task Codecs](#supported-task-codecs) · [Hands-On Tutorial](#hands-on-tutorial) · [STM32 Firmware](#stm32h7-firmware) · [Roadmap](#roadmap)

Online Web Workbench: **[TaskEditor on GitHub Pages](https://haoranyoung09-sys.github.io/AIMEtherCAT-Rust/)**

</div>

---

## Overview

**AIMEtherCAT-Rust** is a full-stack Rust implementation of the [AIMEtherCAT](https://github.com/AIMEtherCAT/) robotics EtherCAT ecosystem. Built around a single `#![no_std]` protocol crate (`aim-ecat-protocol`), it unifies the ETG.1000 EtherCAT master (supporting both Linux `AF_PACKET` real NICs and closed-loop simulators), pure-Rust robotics control algorithms, diagnostic CLI, real-time ROS 2 daemon, C/C++/Python FFI, browser-based TaskEditor, and bare-metal STM32H7 + AX58100 slave firmware without C glue code or closed-source Beckhoff SSC stacks.

> [!NOTE]
> **Highlights**
> - **Byte-for-byte EcatV2 compatibility**: Parses unmodified `TaskEditor` YAML files and compiles identical SDO `arg_buf` payloads and little-endian PDO frames.
> - **Single-source `#![no_std]` protocol across host and MCU**: The exact same zero-heap codecs power both the 1 kHz host master and ~98.5 KB bare-metal STM32H750 / H723 firmware.
> - **Seamless Simulation-to-Hardware workflow**: Verify closed-loop behavior on any host via `mock` or `firmware-sim` (`EcatMaster <-> AX58100 SPI/CoE <-> STM32 slave core`), then switch to physical Linux Ethernet (`AF_PACKET` `0x88A4` + `SCHED_FIFO`/`mlockall`) with `--mock false`.
> - **Multi-ecosystem integration**: Ships ready-to-use ROS 2 (`custom_msgs` + `rclpy` bridge + C++ `rclcpp` example), pure-Rust control (`aim-ctrl-core` + `robot-infantry`), C ABI (`aim-ffi-c`), zero-dep Python `ctypes` (`aim-ffi-py`), and CRC-32 binary IPC (`aim-bridge-ipc`).

---

## Architecture

```text
+---------------------------+        YAML (config.yaml)
|  apps/task-editor (Vue 3) | -------------------------------+
|  PDO ruler · SDO hex view |                                |
+---------------------------+                                v
                                         +----------------------------------------+
+---------------------------+  127.0.0.1 | apps/ecat-daemon · ecat-cli · infantry |
|  bridges/aim-bridge-ros2  | <========> |  1 kHz RT Loop · Watchdog · TokenAuth  |
|  custom_msgs (27 .msg)    |   NDJSON   |  crates/aim-ctrl-core (PID/Kinematics) |
|  rclpy bridge · DDS isol. |            |  crates/aim-ecat-master (EcatMaster)   |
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
        |   MockBackend (Host Sim)  |          |  firmware-sim (Loopback)  |          |  LinuxRawSocketLink (NIC) |
        |   Virtual H750 slave      |          |  aim-ax58100 + slave-core |          |  AF_PACKET 0x88A4 -> H7   |
        +---------------------------+          +---------------------------+          +---------------------------+
```

---

## Project Structure

### Directory Tree

```text
AIMEtherCAT-Rust/
├── Cargo.toml                          # Rust workspace root (Edition 2024, Resolver 3)
├── AGENTS.md / CLAUDE.md               # Security & 127.0.0.1 production deployment rules
├── configs/
│   └── topology/
│       ├── ax58100_bench.yaml          # Single-slave H750 bench config (DJI Motor + IMU + DJI RC)
│       └── robot_full_example.yaml     # Large PDO (0x04) 5-task full robot config
├── crates/                             # Core libraries (L0 / L1 / L2)
│   ├── aim-ecat-protocol/              # [L0 no_std] PDO/SDO wire protocol, 14 task codecs, YAML validator
│   ├── aim-ecat-master/                # [L1 Master] EcatMaster, ETG.1000 RawNicBackend, MockBackend, Linux RT
│   └── aim-ctrl-core/                  # [L2 no_std] PID, filters, Mecanum/Omni kinematics, power limiter, HAL
├── apps/                               # Host applications
│   ├── ecat-cli/                       # Diagnostic CLI (validate/dump-sdo/scan/monitor/jog/export-sii)
│   ├── ecat-daemon/                    # 1 kHz real-time daemon (127.0.0.1 token-authenticated NDJSON server)
│   ├── robot-infantry/                 # Pure-Rust Infantry closed-loop controller (FSM + Chassis + Gimbal)
│   └── task-editor/                    # Vue 3 + TypeScript Web Workbench (127.0.0.1:4173 prod server)
├── bridges/                            # Ecosystem & multi-language bridges
│   ├── aim-bridge-ros2/                # ROS 2 topic router + ros2/{custom_msgs, aim_ecat_ros2_bridge}
│   ├── aim-bridge-ipc/                 # Low-latency CRC-32 framed 127.0.0.1 binary IPC
│   ├── aim-ffi-c/                      # Stable C ABI shared library (cdylib) + include/aim_ecat.h
│   └── aim-ffi-py/                     # Zero-dependency Python ctypes bindings (aim_ecat_py)
├── firmware/                           # Pure-Rust embedded slave firmware (Cortex-M7F)
│   ├── aim-slave-core/                 # [no_std] Zero-heap, zero-unsafe slave engine, 14 tasks & onboard PID
│   ├── aim-ax58100/                    # [no_std] AX58100/ET1100 SPI PDI, ESM, CoE SDO, SII EEPROM generator
│   └── aim-h7-universal/               # Embassy STM32H750VB / STM32H723ZG bare-metal firmware
├── examples/                           # Multi-language integration examples
│   ├── cpp_ros2_pkg/                   # C++17 rclcpp ROS 2 debugging node
│   ├── cpp_ffi_demo/                   # C++17 native demo linking aim_ffi_c (aim_ecat.h)
│   └── python_motor_test/              # Runnable Python ctypes motor test against Release aim_ffi_c
└── docs/                               # Operational & protocol guides
    ├── USER_GUIDE_zh.md                # Full end-to-end operational tutorial (简体中文)
    ├── ROS2_BRIDGE_zh.md               # ROS 2 build, DDS NIC isolation & debugging guide (简体中文)
    └── ax58100_pdo_map.md              # Universal Module SDO/PDO handshake & 14-task byte offsets
```

### Workspace Crates & Applications

| Path | Layer | Description |
| --- | --- | --- |
| [`crates/aim-ecat-protocol`](crates/aim-ecat-protocol) | L0 Protocol | `#![no_std]` wire PDO layouts (`UniversalRxPdo`/`UniversalTxPdo`, `ArgTransferFrame`), little-endian I/O (`f16`), all 14 task codecs & SDO serializers, plus `std` TaskEditor YAML parser/validator. |
| [`crates/aim-ecat-master`](crates/aim-ecat-master) | L1 Master | `DeviceRegistry`, `AimUniversalModule` handshake/recovery state machine, `EcatMaster` cyclic coordinator, `RawNicBackend` (ETG.1000 Linux `AF_PACKET` real NIC), `MockBackend`, `Watchdog`, `DoubleBuffer`, `RtConfig` (Linux `SCHED_FIFO`/`mlockall`). |
| [`crates/aim-ctrl-core`](crates/aim-ctrl-core) | L2 Control Core | Pure `#![no_std]` control algorithms: PID (anti-windup, circular shortest-path wrapping), low-pass & ramp filters, 4-wheel Mecanum/Omni kinematics, SuperCap power limiter, and `RobotHal`. |
| [`apps/ecat-cli`](apps/ecat-cli) | Diagnostic CLI | `validate`, `dump-sdo`, `scan`, `monitor`, `jog`, and `export-sii` subcommands supporting virtual simulators and Linux real NIC (`--mock false`). |
| [`apps/ecat-daemon`](apps/ecat-daemon) | Real-Time Daemon | 1 kHz real-time EtherCAT master daemon exposing a `127.0.0.1`-only, mandatory token-authenticated NDJSON bridge with emergency stop and watchdog zeroing. |
| [`apps/robot-infantry`](apps/robot-infantry) | Pure-Rust Robot App | Pure-Rust RoboMaster Infantry closed-loop chassis/gimbal controller and safety FSM built on `aim-ecat-master` + `aim-ctrl-core`. |
| [`bridges/aim-bridge-ros2`](bridges/aim-bridge-ros2) | ROS 2 Bridge | Topology manifest topic router, `custom_msgs` (27 `.msg` definitions), `aim_ecat_ros2_bridge` (`rclpy` node), and CycloneDDS / FastDDS NIC isolation templates. |
| [`bridges/aim-bridge-ipc`](bridges/aim-bridge-ipc) | Binary IPC | IEEE 802.3 CRC-32 framed binary IPC codec with strict `127.0.0.1` loopback enforcement. |
| [`bridges/aim-ffi-c`](bridges/aim-ffi-c) / [`aim-ffi-py`](bridges/aim-ffi-py) | Multi-Language FFI | Stable C ABI (`cdylib` + `aim_ecat.h`) and zero-dependency Python `ctypes` wrapper (`aim_ecat_py`), accompanied by [`examples/`](examples). |
| [`apps/task-editor`](apps/task-editor) | Web Workbench | Vue 3 + TypeScript EtherCAT topology configurator with interactive PDO memory rulers, live SDO hex viewer, conflict diagnostics, and bidirectional YAML import/export. |
| [`firmware/aim-slave-core`](firmware/aim-slave-core) | Slave Core | Pure `#![no_std]` (zero heap, zero `unsafe`) slave runtime engine: byte-by-byte argument handshake, 14-task dynamic dispatch, DJI onboard PID, CAN/UART/I2C/DSHOT600 codecs, and fail-safe disconnect protection. |
| [`firmware/aim-ax58100`](firmware/aim-ax58100) | AX58100 Stack | Pure `#![no_std]` ASIX AX58100/ET1100 SPI PDI driver, EtherCAT State Machine (INIT/PRE-OP/SAFE-OP/OP), CoE Mailbox SDO server, ETG.1000 SII EEPROM generator, and host loopback simulator. |
| [`firmware/aim-h7-universal`](firmware/aim-h7-universal) | STM32H7 Firmware | Standalone `embassy-stm32` bare-metal firmware supporting STM32H750VB (480 MHz) and STM32H723ZG (550 MHz) in both standard and Large PDO modes. |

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

## Hands-On Tutorial

### 1. Build & Verify the Workspace

```bash
# Run all 50 unit tests and Master <-> STM32/AX58100 closed-loop integration tests
cargo test --workspace

# Verify all 4 embedded/control crates compile in strict bare-metal no_std mode
cargo check -p aim-ecat-protocol -p aim-ctrl-core -p aim-slave-core -p aim-ax58100 --no-default-features

# Build optimized release binaries and shared FFI library (ecat-cli, ecat-daemon, robot-infantry, aim_ffi_c)
cargo build --release --workspace
```

### 2. Configure Topology in Web TaskEditor

Use the hosted workbench at **[haoranyoung09-sys.github.io/AIMEtherCAT-Rust](https://haoranyoung09-sys.github.io/AIMEtherCAT-Rust/)**, or build and serve the production bundle locally on `127.0.0.1:4173`:

```bash
cd apps/task-editor
npm install
npm run restart:prod
```

### 3. Validate, Simulate & Jog with `ecat-cli`

```bash
# Validate TaskEditor YAML configs & dump exact compiled SDO arg_buf hex bytes
./target/release/ecat-cli --config configs/topology/ax58100_bench.yaml validate
./target/release/ecat-cli --config configs/topology/ax58100_bench.yaml dump-sdo

# Run full Master <-> pure-Rust STM32 slave + AX58100 SPI/CoE loopback simulation
./target/release/ecat-cli --config configs/topology/robot_full_example.yaml --backend firmware-sim monitor -n 200

# Safely jog task 0 (motor slot 0) with bounded output and guaranteed zero-stop
./target/release/ecat-cli jog --slave 0 --task 0 --motor-idx 0 --value 500 --duration-ms 300

# Export a ready-to-flash 512-byte ETG.1000 AX58100 SII EEPROM image (with valid CRC-8)
./target/release/ecat-cli export-sii --module h750-large --sn 1008601 --out ax58100_h750_large.bin
```

### 4. Real-Time Daemon & ROS 2 Bridge

Start `ecat-daemon` strictly bound to `127.0.0.1` with an ephemeral 256-bit token:

```bash
./target/release/ecat-daemon \
  --config configs/topology/ax58100_bench.yaml \
  --backend firmware-sim \
  --port 18750 \
  --ephemeral-token-file .run/ecat-daemon.token
```

Verify auth, telemetry streaming, and bounded motor jogging with the standalone Python stdlib client (no ROS 2 required):

```bash
python bridges/aim-bridge-ros2/ros2/aim_ecat_ros2_bridge/aim_ecat_ros2_bridge/client.py \
  --port 18750 --token-file .run/ecat-daemon.token --hz 50 --samples 8 \
  --jog-topic /ecat/sn4587574/app1/write --jog-cmd 800
```

Build and launch the ROS 2 packages (`custom_msgs` + `aim_ecat_ros2_bridge`) on Ubuntu:

```bash
source /opt/ros/$ROS_DISTRO/setup.bash
cd bridges/aim-bridge-ros2/ros2
colcon build --symlink-install
source install/setup.bash

export RMW_IMPLEMENTATION=rmw_cyclonedds_cpp
export CYCLONEDDS_URI="file://$(pwd)/aim_ecat_ros2_bridge/config/cyclonedds_isolated.xml"

ros2 launch aim_ecat_ros2_bridge ecat_bridge.launch.py \
  daemon_port:=18750 \
  token_file:=/absolute/path/to/.run/ecat-daemon.token \
  telemetry_hz:=200
```

### 5. Real Linux EtherCAT NIC Mode (`--mock false`)

> [!IMPORTANT]
> On Linux, direct physical NIC access uses `AF_PACKET` (`0x88A4`) raw sockets and `SCHED_FIFO` real-time scheduling. Grant capabilities via `setcap` (avoid running as `root`) and isolate ROS 2 DDS traffic using `cyclonedds_isolated.xml` / `fastdds_isolated.xml`.

```bash
sudo setcap 'cap_net_raw,cap_sys_nice,cap_ipc_lock+ep' ./target/release/ecat-cli
sudo setcap 'cap_net_raw,cap_sys_nice,cap_ipc_lock+ep' ./target/release/ecat-daemon

./target/release/ecat-cli --config configs/topology/ax58100_bench.yaml -i enp2s0 --mock false scan
./target/release/ecat-daemon --config configs/topology/ax58100_bench.yaml -i enp2s0 --mock false --ephemeral-token-file .run/ecat-daemon.token
```

### 6. Pure-Rust Infantry App & Multi-Language FFI

```bash
# Pure-Rust closed-loop Infantry controller demo (Mecanum + Gimbal + Safety FSM)
./target/release/robot-infantry --config configs/topology/ax58100_bench.yaml --cycles 200 --demo-drive

# Python ctypes FFI motor test loading Release aim_ffi_c directly
python examples/python_motor_test/test_motor_ffi.py

# Build C++17 FFI demo against bridges/aim-ffi-c/include/aim_ecat.h
cmake -S examples/cpp_ffi_demo -B examples/cpp_ffi_demo/build
cmake --build examples/cpp_ffi_demo/build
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
cd firmware/aim-h7-universal && cargo run --release
```

Full pin mappings and flashing instructions are documented in [`firmware/aim-h7-universal/README.md`](firmware/aim-h7-universal/README.md).

---

## Documentation & Security

- [`docs/USER_GUIDE_zh.md`](docs/USER_GUIDE_zh.md) — Complete end-to-end operational tutorial (简体中文)
- [`docs/ROS2_BRIDGE_zh.md`](docs/ROS2_BRIDGE_zh.md) — ROS 2 build, DDS isolation & debugging tutorial (简体中文)
- [`docs/ax58100_pdo_map.md`](docs/ax58100_pdo_map.md) — Universal Module SDO/PDO handshake & 14-task byte offsets

> [!CAUTION]
> **Security Policy**: `ecat-daemon`, `aim-bridge-ipc`, and `apps/task-editor` strictly bind to `127.0.0.1` (never `0.0.0.0`), enforce mandatory session authentication on control interfaces, and automatically zero actuators on watchdog timeout or emergency stop.

---

## Roadmap

- [x] **Phase 1 — Protocol, Master, CLI & Web Workbench**: `#![no_std]` protocol stack, 14 official task codecs, TaskEditor YAML parity, `EcatMaster` fault recovery, `ecat-cli`, and Vue 3 TaskEditor.
- [x] **Phase 1.5 — Pure-Rust STM32H7 + AX58100 Slave Stack**: `aim-slave-core`, `aim-ax58100` SPI PDI/CoE/SII stack, `aim-h7-universal` Embassy firmware for H750VB & H723ZG, and host closed-loop simulation.
- [x] **Phase 2 — ROS 2 Bridge & Real-Time Daemon**: 1 kHz `ecat-daemon` with `127.0.0.1` token-authenticated NDJSON bridge, `custom_msgs` (27 `.msg`), `aim_ecat_ros2_bridge`, and DDS NIC isolation templates.
- [x] **Phase 2.5 — Linux Real-NIC Backend & RT Scheduling**: Pure-Rust ETG.1000 `RawNicBackend` (Linux `AF_PACKET` `0x88A4`) and `SCHED_FIFO` / `sched_setaffinity` / `mlockall` bindings (`--mock false`).
- [x] **Phase 3 — Pure-Rust Control & Multi-Language Bindings**: `#![no_std]` `aim-ctrl-core`, `robot-infantry`, CRC-32 `aim-bridge-ipc`, `aim-ffi-c`, `aim-ffi-py`, and `examples/`.

---

## License

Licensed under the **GNU Lesser General Public License v2.1 (LGPL-2.1)**. See [LICENSE](LICENSE) for details.
