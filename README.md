# AIMEtherCAT-Rust

[English](README.md) | [简体中文](README_zh.md)

A Rust-based EtherCAT master stack and protocol layer for **AIM Robotics**, designed for **STM32H750 + AX58100** EtherCAT slaves with 1 kHz cyclic PDO exchange, CAN-over-EtherCAT device codecs, and robotics control.

---

## Architecture & Workspace Layout

The workspace uses a layered architecture organized by development phase (see [`Cargo.toml`](Cargo.toml)):

### Phase 1 — Protocol, Master Driver & Bring-up CLI (Active)

| Crate / App | Layer | Description |
| --- | --- | --- |
| [`crates/aim-ecat-protocol`](crates/aim-ecat-protocol) | **L0 Protocol** | `#![no_std]`-compatible PDO memory layouts (`SlaveRxPdo` 100 B / `SlaveTxPdo` 104 B / `CanSlot` 12 B), YAML topology parser (`TopologyConfig`), and device codecs for DJI motors (`M3508` / `GM6020` / `M2006`), Damiao motors, IMU, and RC (`DR16` / `SBUS`). |
| [`crates/aim-ecat-master`](crates/aim-ecat-master) | **L1 Master** | `EcatMaster` state machine & cyclic PDO loop, `TransportBackend` trait with `MockBackend` loopback (`ethercrab` real NIC backend planned), `Watchdog` automatic zero-torque e-stop, `DoubleBuffer` snapshot store, and `RtConfig` / `JitterStats` for Linux RT scheduling (`SCHED_FIFO`) and cycle jitter telemetry. |
| [`apps/ecat-cli`](apps/ecat-cli) | **CLI** | Hardware bring-up & diagnostic CLI supporting `scan`, `monitor`, and `jog` subcommands. |

### Phase 2 & 3 — Bridges, Control & Examples (Planned / Scaffolded)

- `crates/aim-ctrl-core` — Core robotics control & HAL abstractions
- `apps/robot-infantry`, `apps/ecat-daemon` — Robot application & daemon
- `bridges/` — `aim-bridge-ros2`, `aim-bridge-ipc`, `aim-ffi-c`, `aim-ffi-py`
- `examples/` — `cpp_ffi_demo`, `cpp_ros2_pkg`, `python_motor_test`

### Configuration & Documentation

- [`configs/topology/ax58100_bench.yaml`](configs/topology/ax58100_bench.yaml) — Sample 1 kHz single-slave bench topology configuration
- [`docs/ax58100_pdo_map.md`](docs/ax58100_pdo_map.md) — STM32H750 + AX58100 EtherCAT PDO byte-offset specification

---

## Quick Start

### Prerequisites

- [Rust](https://www.rust-lang.org/tools/install) toolchain (Edition `2024`, Cargo resolver `3`)

### Build & Test

```bash
cargo test
```

### Run `ecat-cli` (Mock Loopback Mode)

By default, `ecat-cli` runs with `--mock` enabled so you can test the 1 kHz cyclic PDO pipeline on any host without physical EtherCAT hardware:

```bash
# Scan configured topology / mock bus
cargo run -p ecat-cli -- scan

# Run 1 kHz cyclic PDO monitor for 1000 cycles
cargo run -p ecat-cli -- monitor -n 1000

# Jog motor 0 on slave 0, CAN bus 0 with bounded current (clamped to [-3000, 3000])
cargo run -p ecat-cli -- jog --slave 0 --bus 0 --motor-idx 0 --current 500 --duration-ms 500
```

You can specify a custom topology YAML file with `--config`:

```bash
cargo run -p ecat-cli -- --config configs/topology/ax58100_bench.yaml scan
```

---

## License

See [LICENSE](LICENSE) for details.
