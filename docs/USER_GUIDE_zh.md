# AIMEtherCAT-Rust 项目实战操作教程

本教程面向首次接触 **AIMEtherCAT-Rust** 的电控工程师与开发者，完整演示从**环境搭建 → Web 可视化拓扑配置 (`TaskEditor`) → CLI 校验与虚拟总线联调 (`ecat-cli`) → 手动调优 `config.yaml` → 在自定义 Rust 程序中集成主站与协议库**的端到端操作流程。

---

## 目录

1. [项目架构与当前能力说明](#1-项目架构与当前能力说明)
2. [环境准备与构建验证](#2-环境准备与构建验证)
3. [实战一：使用 Web TaskEditor 可视化配置拓扑](#3-实战一使用-web-taskeditor-可视化配置拓扑)
4. [实战二：使用 `ecat-cli` 进行校验、SDO 核对、1 kHz 监控与点动](#4-实战二使用-ecat-cli-进行校验sdo-核对1-khz-监控与点动)
5. [实战三：手写与调优 `config.yaml` 关键规范](#5-实战三手写与调优-configyaml-关键规范)
6. [实战四：在自定义 Rust 工程中嵌入主站与协议层](#6-实战四在自定义-rust-工程中嵌入主站与协议层)
7. [常见问题排查（FAQ）](#7-常见问题排查faq)

---

## 1. 项目架构与当前能力说明

项目采用分层工作区设计，与官方 [AIMEtherCAT](https://github.com/AIMEtherCAT/)（`EcatV2_Master` / `H750` / `H723` / `HPM6E80` / `TaskEditor`）保持线级协议一致：

| 模块 | 路径 | 职责与当前状态 |
| --- | --- | --- |
| **L0 协议层** | `crates/aim-ecat-protocol` | 已完成：`#![no_std]` 线级 PDO/SDO 编解码、全部 14 种外设任务、TaskEditor YAML 解析校验与 `arg_buf` 编译。 |
| **L1 主站层** | `crates/aim-ecat-master` | 已完成：`DeviceRegistry`、`AimUniversalModule` 逐字节握手/RTT/热恢复状态机、无锁 `Watchdog`、双缓冲快照、`MockBackend` 虚拟从站仿真器。 |
| **调试 CLI** | `apps/ecat-cli` | 已完成：`validate`、`dump-sdo`、`scan`、`monitor`、`jog` 五大子命令（默认运行在 `--mock true` 虚拟从站模式）。 |
| **Web 配置台** | `apps/task-editor` | 已完成：Vue 3 + TypeScript 可视化配置台，支持双向 YAML 导入导出、PDO 标尺、SDO Hex 对照与冲突诊断。 |

> **当前阶段边界提示**
> - **现已可用**：无硬件全链路仿真联调、官方 `EcatV2_Master` `config.yaml` 生成与字节级校验、`#![no_std]` 下位机协议复用。
> - **下一阶段演进**：真实 Linux 网卡收发后端（`ethercrab` / SOEM NIC `TransportBackend` 实现）及 Linux `libc` `SCHED_FIFO` / `mlockall` 系统调用绑定尚未接入；当前 `ecat-cli` 传入 `--mock false` 会明确提示退出。

---

## 2. 环境准备与构建验证

### 2.1 安装依赖工具链

- **Rust 工具链**：需要支持 Edition `2024` 与 Cargo resolver `3`（推荐通过 [rustup](https://rustup.rs/) 安装最新稳定版）：
  ```bash
  rustc --version
  cargo --version
  ```
- **Node.js（使用 Web TaskEditor 时需要）**：推荐 Node.js `>= 20` LTS（自带 `npm`）：
  ```bash
  node -v
  npm -v
  ```
  > **Windows PowerShell 提示**：如果系统执行策略阻止运行 `npm.ps1`，在 PowerShell 中请使用 `npm.cmd` 替代 `npm`。

### 2.2 编译与测试整个工作区

在仓库根目录执行：

```bash
# 1. 运行全部 Rust 单元测试与集成测试（含 SDO 握手、断线热恢复、错板拒绝）
cargo test

# 2. 验证 L0 协议层可在裸机 no_std 环境下编译（供 STM32H750/H723/HPM6E80 固件复用）
cargo check -p aim-ecat-protocol --no-default-features

# 3. 编译 Release 生产二进制（输出至 target/release/ecat-cli）
cargo build --release
```

---

## 3. 实战一：使用 Web TaskEditor 可视化配置拓扑

`TaskEditor` 是生成与核对 `config.yaml` 的推荐入口，可彻底避免手算 `sdo_len`、`pdoread_offset` 和 `pdowrite_offset` 出错。

### 3.1 启动生产模式本地服务

根据安全规范，本地启动与任何反代/内网穿透入口都**仅允许运行编译后的生产静态服务**，且监听地址严格锁定在 `127.0.0.1`：

```bash
cd apps/task-editor

# 首次运行安装前端依赖
npm install

# 一键运行协议测试 → 构建 dist/ → 以后台生产模式启动并健康检查 (http://127.0.0.1:4173)
npm run restart:prod
```

- 如需前台启动以便直接观察日志，可执行 `npm start`。
- 浏览器访问：`http://127.0.0.1:4173`。

### 3.2 可视化配置五步操作流程

1. **载入模板或新建从站**
   - **快速上手**：点击右上角「**预设模板 ▾**」，选择内置模板之一（如 `桌面单从站联调台`、`多任务大 PDO 机器人`、`步兵双从站架构` 或 `HPM6E80 单路 CAN`）。
   - **从零新建**：在「**模块配置 (Module Settings)**」页点击上方按钮添加从站：
     - `H750 Universal Module (0x03)`：TxPDO 80B / RxPDO 80B
     - `H750 Universal Module (Large PDO V.) (0x04)`：TxPDO 112B / RxPDO 80B（外设多时首选）
     - `HPM6E80 Universal Module (0x05)`：TxPDO 80B / RxPDO 80B（当前固件仅支持 CAN1 + DJI Motor）
   - **导入已有配置**：点击右上角「**导入 YAML**」，或直接将已有 `config.yaml` 拖拽到浏览器任意区域。

2. **填写从站序列号（SN）**
   - 在从站行中将 **序列号 (SN)** 改为实际板卡烧录的 32 位十进制整数（可先通过 `ecat-cli scan` 读取 SDO `0x1018:04` 获取）。
   - 若 SN 非法或与其他从站重复，输入框会标红并在顶部提示错误。

3. **添加并配置外设任务**
   - 展开从站行，在「**添加任务 (Add Task)**」区域按需点击传感器/遥控器或电机/PWM 按钮（鼠标悬停可预览该任务占用的 Tx/Rx 字节数）。
   - 展开具体任务卡片，配置：
     - **断线保护策略**：`Reset to Default (0x02)`（推荐，电机归零禁能）或 `Keep Last (0x01)`。
     - **总线与 ID 参数**：例如 DJI 电机勾选 1~4 号槽位后，可点击「**自动填充反馈 ID**」一键根据 `0x200 / 0x1FF / 0x2FF / 0x1FE / 0x2FE` 生成对应 `0x201..0x20B`；若选择速度环（`0x02`）或单圈位置环（`0x03`），表格中直接填写下位机板载 PID 参数。
     - **ROS 2 话题**：留空时自动按 `/ecat/sn<SN>/app<N>/read|write` 生成；点击「**查看消息结构 ▾**」可核对对应 `custom_msgs` 字段。

4. **检查 PDO 字节标尺与实时诊断**
   - 每个从站面板内实时显示 **TxPDO（从站→主站）** 和 **RxPDO（主站→从站）** 彩色字节标尺，点击任意色块可定位到对应任务。
   - 若标准版 H750 的 TxPDO 超过 80B（且 ≤ 112B），页面会给出「**一键切换至 Large PDO V. (112B)**」按钮。
   - 切换到顶部第二个标签页「**配置生成 (Config Generator)**」，检查诊断横幅：
     - **ERROR（红色）**：SN 非法/重复、从站无任务、PDO 溢出、DM 量程非正、HPM6E80 不支持的任务等，必须修复。
     - **WARN（黄色）**：同 CAN 总线 ID 冲突、同板卡外设（如 UART/TIM/I2C/遥控串口）重复占用等，点击条目可直接跳转回出错任务。

5. **核对 SDO 字节流并导出 `config.yaml`**
   - 在「**配置生成**」页顶部选择导出模式：
     - **`Rust 完整配置`**：包含 `interface`、`cycle_us`、`watchdog_timeout_ms`、`rt_cpu` 与 `module_type`，适合直接喂给 `ecat-cli` 与 `aim-ecat-master`。
     - **`EcatV2 纯净模式`**：仅输出 `slaves:` 节点，与官方 C++ `EcatV2_Master` 完全兼容。
   - 点击从站卡片上的「**SDO Hex**」，鼠标悬停右侧任务分段可高亮对应小端序字节范围，用于与固件或 `ecat-cli dump-sdo` 逐字节核对。
   - 按 `Ctrl+S` 或点击「**下载 config.yaml**」保存文件（例如放到 `configs/topology/my_robot.yaml`）。

---

## 4. 实战二：使用 `ecat-cli` 进行校验、SDO 核对、1 kHz 监控与点动

编译完成后，可以直接运行 Release 二进制（Windows 为 `.\target\release\ecat-cli.exe`，Linux/macOS 为 `./target/release/ecat-cli`），下文以 `./target/release/ecat-cli` 为例。

### 4.1 离线校验 YAML（`validate`）

在将配置下发到真实机器人之前，先执行离线校验，确认 YAML 标签范围、无重复 SN、`sdo_len`、`task_count`、PDO 越界与偏移重叠全部无误：

```bash
./target/release/ecat-cli --config configs/topology/ax58100_bench.yaml validate
./target/release/ecat-cli --config configs/topology/robot_full_example.yaml validate
```

成功输出示例：

```text
Validating 'configs/topology/ax58100_bench.yaml' (interface='enp2s0', cycle=1000us, slaves=1)
  [OK] sn4587574 (H750UniversalModule, sdo_len=42B, TxPDO=49/80B, RxPDO=3/80B, tasks=3)
       - app_1: DJI_MOTOR (type=0x05, rx_off=0 len=3, tx_off=0 len=9)
       - app_2: HIPNUC_IMU (type=0x03, rx_off=0 len=0, tx_off=9 len=21)
       - app_3: DJIRC (type=0x01, rx_off=0 len=0, tx_off=30 len=19)
Validation passed.
```

### 4.2 导出编译后的 SDO 参数字节流（`dump-sdo`）

将 YAML 编译为实际下发给 STM32/HPM6E80 的二进制 `arg_buf` 并按 16 字节一行十六进制打印，方便与下位机串口日志或 `TaskEditor` 的 SDO Hex 抽屉逐字节比对：

```bash
./target/release/ecat-cli --config configs/topology/robot_full_example.yaml dump-sdo
```

首字节 `05` 表示 `task_count = 5`，随后紧跟各任务的 `task_type` 与小端序参数。

### 4.3 扫描总线并核对从站身份与固件版本（`scan`）

```bash
./target/release/ecat-cli --config configs/topology/ax58100_bench.yaml scan
```

该命令会依次执行：总线枚举 → `DeviceRegistry` 匹配 `(vendor_id, product_code)` → CoE SDO 读取序列号 (`0x1018:04`) 与固件版本 (`0x100A:00`) → 写入 `sdo_len` (`0x8000:00`) → 安全切回 `INIT`。

### 4.4 全任务 SDO 握手与 1 kHz 周期遥测监控（`monitor`）

```bash
# 运行 500 个 1 kHz 周期，每 100 周期打印一次全任务遥测、WKC、RTT 时延与执行抖动
./target/release/ecat-cli --config configs/topology/robot_full_example.yaml monitor -n 500 --print-every 100
```

参数说明：
- `-n / --cycles <N>`：握手完成后运行的 OP 周期数（设为 `0` 表示持续运行）。
- `--print-every <N>`：每隔多少个周期输出一次遥测摘要。
- `-i / --interface <IFACE>`：覆盖 YAML 中的 `interface` 网卡名。
- `RUST_LOG=debug`：设置环境变量可查看逐字节 SDO 握手传输细节（如 `RUST_LOG=debug ./target/release/ecat-cli ... monitor -n 50`）。

运行结束时会汇总主站周期执行时间（`avg` / `max` / `overruns`）及每个从站的 RTT 往返时延（`avg` / `min` / `max`）。

### 4.5 有界安全电机点动测试（`jog`）

支持对 `DJI_MOTOR`、`DM_MOTOR`、`LK_MOTOR`（电流/力矩/速度模式）和 `DD_MOTOR` 执行限幅点动测试，并在结束后自动发送安全零值并切回 `INIT`：

```bash
# 对 0 号从站的第 0 个任务（app_1）的 0 号电机槽位，施加 500 电流并持续 300ms
./target/release/ecat-cli \
  --config configs/topology/ax58100_bench.yaml \
  jog --slave 0 --task 0 --motor-idx 0 --value 500 --duration-ms 300

# 对 robot_full_example.yaml 中 app_2 (task=1, 达妙 MIT 电机) 点动
./target/release/ecat-cli \
  --config configs/topology/robot_full_example.yaml \
  jog --slave 0 --task 1 --value 800 --duration-ms 400
```

安全保护机制：
- `--value` 会被强制限幅至 `[-3000, 3000]`（达妙电机自动按 `/1000.0` 缩放并限幅力矩至 `[-2.0, 2.0] N·m`）。
- 点动结束或中途报错时，主站会调用 `shutdown()` 覆写所有任务安全初值、发送一帧安全 PDO 并将从站退回 `INIT`。

---

## 5. 实战三：手写与调优 `config.yaml` 关键规范

如果你需要直接编辑或审查 `configs/topology/*.yaml`，请留意以下要点：

1. **顶层主站参数**（可选，缺省值兼容官方纯 `slaves:` 文件）：
   ```yaml
   interface: enp2s0          # 网卡名，默认 enp2s0
   cycle_us: 1000             # 周期 (微秒)，必须 > 0，1000 = 1 kHz
   watchdog_timeout_ms: 20    # 看门狗超时 (毫秒)，必须 > 0
   rt_cpu: 2                  # 可选：Linux 实时线程绑定核心号
   ```
2. **自定义 YAML 标签与严格溢出检查**：
   - 支持 `!uint8_t`、`!int8_t`、`!uint16_t`、`!int16_t`、`!uint32_t`、`!int32_t`、`!float`、`!std::string`（也支持十六进制如 `!uint32_t 0x201`）。
   - 解析器会进行严格范围校验（例如 `!uint8_t 300` 会直接报错而非静默截断）。
3. **模块型号与 PDO 容量限制**：
   - `module_type: !uint32_t 0x03` → `H750UniversalModule`（Tx ≤ 80B, Rx ≤ 80B, 固件 ≥ 8）
   - `module_type: !uint32_t 0x04` → `H750UniversalModule (Large PDO V.)`（Tx ≤ 112B, Rx ≤ 80B, 固件 ≥ 8）
   - `module_type: !uint32_t 0x05` → `HPM6E80UniversalModule`（Tx ≤ 80B, Rx ≤ 80B, 固件 ≥ 1）
4. **任务偏移与长度核对**：
   - 全部 14 种任务的 Tx/Rx 字节长度详见 [`docs/ax58100_pdo_map.md`](ax58100_pdo_map.md)。
   - 修改任何任务后，务必执行 `ecat-cli --config <file> validate` 验证 `sdo_len` 与偏移不冲突。

---

## 6. 实战四：在自定义 Rust 工程中嵌入主站与协议层

### 6.1 上位机控制循环集成（`aim-ecat-master`）

以下示例展示如何加载 TaskEditor YAML、完成 SDO 参数握手、以 1 kHz 下发电机控制指令、无拷贝读取遥测快照并处理热恢复：

```rust
use std::time::Duration;
use aim_ecat_master::{EcatMaster, MockBackend};
use aim_ecat_protocol::config::TopologyConfig;
use aim_ecat_protocol::devices::{TaskCommand, TaskFeedback};
use aim_ecat_protocol::devices::dji::{DjiMotorCmd, DjiMotorGroupCmd};

fn run_control_loop() -> Result<(), Box<dyn std::error::Error>> {
    // 1. 加载并校验 TaskEditor YAML
    let topology = TopologyConfig::from_file("configs/topology/ax58100_bench.yaml")?;
    topology.validate()?;

    // 2. 创建主站并启动（未来接入真实网卡时，只需替换 MockBackend 为对应的 TransportBackend 实现）
    let mut master = EcatMaster::new(topology, MockBackend::new());
    master.start()?;

    // 3. 等待全部从站完成逐字节 SDO 参数握手并进入 SLAVE_CONFIRM_READY
    let cycles = master.wait_until_ready(1000)?;
    println!("All slaves ready in {cycles} cycles");

    // 4. 构造控制指令并执行周期交互
    let mut dji_cmd = DjiMotorGroupCmd::default();
    dji_cmd.motors[0] = DjiMotorCmd { enable: 1, cmd: 600 };

    for tick in 0..200 {
        // 下发指令会自动喂狗（kick watchdog）；若模式/通道与 YAML 不匹配会立即返回错误
        master.write_task_command(0, 0, &TaskCommand::DjiMotor(dji_cmd))?;
        master.step()?;

        // 定期执行健康检查与断线热恢复（检测到 WKC 异常会自动重配并校验 SN 防错插）
        if tick % 50 == 0 {
            master.check_health_and_recover()?;
        }

        // 零拷贝读取最新双缓冲遥测快照
        master.read_snapshot_with(|snap| {
            if let Some(slave) = snap.slaves.first()
                && let Some(task) = slave.tasks.first()
                && let TaskFeedback::DjiMotor(fb) = task.feedback
            {
                let m1 = fb.motors[0];
                if tick % 50 == 0 {
                    println!("tick={tick} rpm={} ecd={} rtt={:.3}ms", m1.rpm, m1.ecd, slave.latency_ms);
                }
            }
        });

        std::thread::sleep(Duration::from_millis(1));
    }

    // 5. 安全停机（写安全初值并切回 INIT）
    master.shutdown()?;
    Ok(())
}
```

### 6.2 在嵌入式下位机中复用 `#![no_std]` 协议层

在 STM32H750 / STM32H723 / HPM6E80 的 Rust 固件 `Cargo.toml` 中关闭默认 `std` 特性即可零分配复用全部 PDO 帧与 14 种外设编解码：

```toml
[dependencies]
aim-ecat-protocol = { path = "../crates/aim-ecat-protocol", default-features = false }
```

### 6.3 接入自定义真实网卡后端

实现 `aim_ecat_master::TransportBackend` trait（包含 `scan`、`sdo_read`、`sdo_write`、`request_state`、`read_state`、`exchange`、`expected_wkc` 7 个方法）即可无缝接入 `EcatMaster<YourNicBackend>`，无需修改任何上层协议状态机或任务编解码代码。

---

## 7. 常见问题排查（FAQ）

| 现象 / 报错 | 原因分析 | 解决方法 |
| --- | --- | --- |
| `declared sdo_len (X) does not match compiled arg_buf length (Y)` | 手动增删任务参数后未同步更新 `sdo_len` | 将配置拖入 Web `TaskEditor` 重新导出，或根据报错提示将 `sdo_len` 改为 `Y` |
| `TxPDO range [start..end) overflows H750UniversalModule limit (80 bytes)` | 单从站遥测任务总字节超过标准版 80B 上限 | 在 `TaskEditor` 一键切换为 `H750 Large PDO V.`（`module_type: !uint32_t 0x04`，上限 112B），或拆分到第二个从站 |
| `duplicate slave serial number snXXXX` | YAML 中配置了两个相同 `sn` 的从站 | 修改为每块板卡真实的唯一硬件 SN |
| `Slave reconnected with different board SN; recovery rejected` | 热插拔重连时，该槽位插入了不同序列号的板卡 | 安全防呆机制生效，避免错配参数驱动执行器；请换回原板卡或重新配置后重启主站 |
| `DM motor command control_type does not match task config` | 代码下发的 `DmMotorCmd` / `LkMotorCmd` 变体与 YAML 中 `sdowrite_control_type` 不一致 | 检查并统一代码命令模式与 YAML 配置，防止写穿相邻任务 PDO 区域 |
| `Watchdog tripped! Overriding all slaves with safe init outputs.` | 超过 `watchdog_timeout_ms` 未调用 `write_task_command` 或 `kick_watchdog` | 检查控制线程是否阻塞，或按需调大 `watchdog_timeout_ms`；只读监控循环需周期调用 `kick_watchdog()` |
| Windows PowerShell 运行 `npm` 报错 `running scripts is disabled` | 系统禁止加载 `npm.ps1` | 改用 `npm.cmd`（如 `npm.cmd run restart:prod`） |
| `Refusing to bind to "0.0.0.0"` | 尝试修改 `HOST` 环境变量暴露监听地址 | 生产静态服务强制锁定 `127.0.0.1`，如需远程访问请通过受控反向代理或鉴权隧道转发 `127.0.0.1:4173` |
