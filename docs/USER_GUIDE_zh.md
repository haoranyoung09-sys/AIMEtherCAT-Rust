# AIMEtherCAT-Rust 项目实战操作教程

本教程面向首次接触 **AIMEtherCAT-Rust** 的电控工程师、ROS 2 开发者与嵌入式开发者，完整覆盖从 **项目结构认知 → 环境搭建 → Web 可视化配置 (`TaskEditor`) → `ecat-cli` 校验/仿真/点动/真机网卡 → ROS 2 实时桥接 (`ecat-daemon`) → 纯 Rust 步兵电控 (`robot-infantry`) → Python / C++ FFI 与二进制 IPC → STM32H7 + AX58100 裸机固件烧录 → FAQ** 的全链路实战流程。

---

## 目录

1. [项目结构与分层架构](#1-项目结构与分层架构)
2. [环境准备与全工作区编译验证](#2-环境准备与全工作区编译验证)
3. [实战一：使用 Web TaskEditor 可视化配置拓扑](#3-实战一使用-web-taskeditor-可视化配置拓扑)
4. [实战二：使用 `ecat-cli` 校验、闭环仿真、点动与真机网卡联调](#4-实战二使用-ecat-cli-校验闭环仿真点动与真机网卡联调)
5. [实战三：使用 `ecat-daemon` 与 ROS 2 进行机器人调试](#5-实战三使用-ecat-daemon-与-ros-2-进行机器人调试)
6. [实战四：运行与二次开发纯 Rust 步兵电控（`aim-ctrl-core` + `robot-infantry`）](#6-实战四运行与二次开发纯-rust-步兵电控aim-ctrl-core--robot-infantry)
7. [实战五：Python (`aim-ffi-py`)、C++ (`aim-ffi-c`) 与二进制 IPC 调用](#7-实战五python-aim-ffi-pyc-aim-ffi-c-与二进制-ipc-调用)
8. [实战六：STM32H750 / H723 + AX58100 纯 Rust 从站固件编译与烧录](#8-实战六stm32h750--h723--ax58100-纯-rust-从站固件编译与烧录)
9. [手写与调优 `config.yaml` 关键规范](#9-手写与调优-configyaml-关键规范)
10. [常见问题排查（FAQ）](#10-常见问题排查faq)

---

## 1. 项目结构与分层架构

```text
AIMEtherCAT-Rust/
├── Cargo.toml                          # Rust 工作区（Edition 2024，Resolver 3）
├── configs/topology/                   # TaskEditor 兼容 YAML 拓扑样例
│   ├── ax58100_bench.yaml              # 单从站桌面联调台（DJI 电机 + IMU + DJI RC）
│   └── robot_full_example.yaml         # 大 PDO (0x04) 5 任务全外设机器人配置
├── crates/                             # 核心库层
│   ├── aim-ecat-protocol/              # [L0 no_std] PDO/SDO 线级协议、14 种任务编解码、YAML 校验器
│   ├── aim-ecat-master/                # [L1 主站]   EcatMaster、ETG.1000 RawNicBackend、MockBackend、RT
│   └── aim-ctrl-core/                  # [L2 no_std] PID、低通/斜坡滤波、麦轮/全向轮运动学、超电功控
├── apps/                               # 可执行应用层
│   ├── ecat-cli/                       # 诊断 CLI（validate/dump-sdo/scan/monitor/jog/export-sii）
│   ├── ecat-daemon/                    # 1 kHz 实时主站守护进程（127.0.0.1 强制 Token 鉴权 NDJSON 服务）
│   ├── robot-infantry/                 # 纯 Rust 步兵电控闭环示例（安全 FSM + 底盘 + 云台）
│   └── task-editor/                    # Vue 3 + TypeScript Web 拓扑配置台（127.0.0.1:4173）
├── bridges/                            # 多生态桥接层
│   ├── aim-bridge-ros2/                # ROS 2 路由库 + ros2/{custom_msgs, aim_ecat_ros2_bridge}
│   ├── aim-bridge-ipc/                 # IEEE 802.3 CRC-32 二进制帧 IPC（127.0.0.1 环回）
│   ├── aim-ffi-c/                      # C ABI 动态库（cdylib）+ include/aim_ecat.h
│   └── aim-ffi-py/                     # 零依赖 Python ctypes 封装包（aim_ecat_py）
├── firmware/                           # 纯 Rust 嵌入式从站固件栈（ARM Cortex-M7F）
│   ├── aim-slave-core/                 # [no_std] 零堆/零 unsafe 从站引擎与 14 任务
│   ├── aim-ax58100/                    # [no_std] AX58100/ET1100 SPI PDI、ESM、CoE SDO、SII EEPROM
│   └── aim-h7-universal/               # Embassy STM32H750VB / H723ZG 裸机固件工程
├── examples/                           # 跨语言调用示例
│   ├── cpp_ros2_pkg/                   # C++17 rclcpp ROS 2 联调节点
│   ├── cpp_ffi_demo/                   # C++17 链接 aim_ffi_c 示例
│   └── python_motor_test/              # Python ctypes 驱动电机闭环脚本
└── docs/                               # 实战教程与协议规范
```

---

## 2. 环境准备与全工作区编译验证

### 2.1 依赖工具链

| 工具 | 说明 | 验证命令 |
| --- | --- | --- |
| **Rust**（Edition 2024） | 必装，用于编译工作区所有 crate、CLI、守护进程与 FFI | `rustc --version && cargo --version` |
| **Python 3.9+** | 推荐，用于无 ROS 2 客户端联调与 `aim-ffi-py` | `python --version` |
| **Node.js 20+** | 可选，用于本地构建启动 `apps/task-editor` | `node -v && npm -v` |
| **ROS 2 (Humble/Iron/Jazzy)** | 可选，用于编译运行 `custom_msgs` 与 `aim_ecat_ros2_bridge` | `ros2 --version` |
| **ARM 目标 + `probe-rs`** | 可选，用于交叉编译并烧录 `firmware/aim-h7-universal` | `rustup target add thumbv7em-none-eabihf` |

> [!TIP]
> **Windows PowerShell 提示**：若系统策略阻止 `npm.ps1`，请用 `npm.cmd` 替代 `npm`。

### 2.2 全工作区测试与 Release 编译

在仓库根目录执行：

```bash
# 1. 运行工作区全部单元测试与集成测试（协议、ETG.1000 线级环回、电控核心、ROS 2 路由、鉴权守护进程、STM32 闭环）
cargo test --workspace

# 2. 验证 4 个核心 crate 在严格裸机 no_std 下编译通过
cargo check -p aim-ecat-protocol -p aim-ctrl-core -p aim-slave-core -p aim-ax58100 --no-default-features

# 3. 编译全部 Release 生产二进制与动态库（ecat-cli、ecat-daemon、robot-infantry、aim_ffi_c）
cargo build --release --workspace
```

---

## 3. 实战一：使用 Web TaskEditor 可视化配置拓扑

`TaskEditor` 是生成与核对 `config.yaml` 的推荐入口，可自动计算 `sdo_len`、`pdoread_offset` 与 `pdowrite_offset`。

### 3.1 以 `127.0.0.1` 生产模式启动本地服务

```bash
cd apps/task-editor
npm install
npm run restart:prod   # 协议测试 -> 构建 dist/ -> 严格绑定 127.0.0.1:4173 启动并健康检查
```

- 前台运行查看日志请用 `npm start`，浏览器访问 `http://127.0.0.1:4173`。
- 也可直接使用在线版本：[haoranyoung09-sys.github.io/AIMEtherCAT-Rust](https://haoranyoung09-sys.github.io/AIMEtherCAT-Rust/)。

### 3.2 五步完成拓扑配置

1. **载入模板 / 导入 YAML / 新建从站**：支持选择预设模板、直接拖拽已有 `config.yaml` 或新建 `H750 (0x03)`、`H750 Large PDO (0x04)`、`HPM6E80 (0x05)`。
2. **填写从站序列号（SN）**：填入板卡实际烧录的 32 位十进制 SN（可先用 `ecat-cli scan` 读取 SDO `0x1018:04`）。
3. **添加外设任务**：配置总线实例、CAN ID（大疆电机支持一键自动填充反馈 ID）、板载 PID、断线保护策略（推荐 `Reset to Default 0x02`）以及 ROS 2 话题名（留空默认生成 `/ecat/sn<SN>/app<N>/read|write`）。
4. **检查 PDO 字节标尺与冲突诊断**：超过 80 B 时可一键升级为 Large PDO（112 B）；在「**配置生成**」页排查所有红色 `ERROR` 与黄色 `WARN`。
5. **核对 SDO Hex 并下载 `config.yaml`**：支持「`Rust 完整配置`」与「`EcatV2 纯净模式`」两种导出格式。

---

## 4. 实战二：使用 `ecat-cli` 校验、闭环仿真、点动与真机网卡联调

> [!NOTE]
> Windows 下将 `./target/release/ecat-cli` 替换为 `.\target\release\ecat-cli.exe`；首次联调建议优先使用 `--backend firmware-sim` 验证全链路 SDO/PDO/CAN 编解码。

### 4.1 离线校验与 SDO 字节核对

```bash
# 校验 YAML 标签范围、SN 唯一性、sdo_len、PDO 越界与重叠
./target/release/ecat-cli --config configs/topology/ax58100_bench.yaml validate
./target/release/ecat-cli --config configs/topology/robot_full_example.yaml validate

# 打印逐字节编译后的 SDO arg_buf 十六进制内容
./target/release/ecat-cli --config configs/topology/robot_full_example.yaml dump-sdo
```

### 4.2 扫描、1 kHz 监控与全栈固件仿真

```bash
# 扫描总线并核对 SN (0x1018:04) 与软件版本 (0x100A:00)
./target/release/ecat-cli --config configs/topology/ax58100_bench.yaml scan

# MockBackend 轻量仿真 1 kHz 周期监控
./target/release/ecat-cli --config configs/topology/robot_full_example.yaml monitor -n 500 --print-every 100

# 全栈闭环仿真：真实 Rust 主站 <-> AX58100 SPI/CoE 栈 <-> STM32 从站固件引擎
./target/release/ecat-cli --config configs/topology/robot_full_example.yaml --backend firmware-sim monitor -n 200 --print-every 50
```

### 4.3 安全限幅点动与 AX58100 SII EEPROM 导出

```bash
# 对 0 号从站第 0 个任务 (app_1) 的 0 号电机施加 500 电流并持续 300ms，结束后自动归零退回 INIT
./target/release/ecat-cli --config configs/topology/ax58100_bench.yaml \
  jog --slave 0 --task 0 --motor-idx 0 --value 500 --duration-ms 300

# 生成 512B ETG.1000 AX58100 SII EEPROM 烧录镜像（自动计算 CRC-8）
./target/release/ecat-cli export-sii --module h750-large --sn 1008601 --out ax58100_h750_large.bin
```

### 4.4 Linux 物理网口真机模式（`--mock false`）

> [!WARNING]
> 接入真机前请确保机器人轮组/执行器已架空，并提前通过 `setcap` 授予无 root 原始套接字与实时调度权限（切勿长期以 `root` 身份运行调试节点）。

```bash
sudo setcap 'cap_net_raw,cap_sys_nice,cap_ipc_lock+ep' ./target/release/ecat-cli

# 通过 Linux AF_PACKET (EtherType 0x88A4) 直接扫描并监控物理网口 enp2s0
./target/release/ecat-cli --config configs/topology/ax58100_bench.yaml -i enp2s0 --mock false scan
./target/release/ecat-cli --config configs/topology/ax58100_bench.yaml -i enp2s0 --mock false monitor -n 500
```

---

## 5. 实战三：使用 `ecat-daemon` 与 ROS 2 进行机器人调试

> [!IMPORTANT]
> `ecat-daemon` 将 1 kHz EtherCAT 硬实时线程与 ROS 2 DDS 回调彻底隔离，严格锁定 `127.0.0.1` 监听且强制 Token 鉴权（兼容 **ROS 2 Humble / Iron / Jazzy**）。真机联调请务必开启 DDS 网卡隔离，防止广播包干扰 EtherCAT 网口。

### 5.1 启动 `ecat-daemon`

```bash
# 仿真模式（自动生成 256-bit 临时密钥到已被 .gitignore 忽略的 .run/ecat-daemon.token）
./target/release/ecat-daemon \
  --config configs/topology/ax58100_bench.yaml \
  --backend firmware-sim \
  --port 18750 \
  --ephemeral-token-file .run/ecat-daemon.token

# Linux 真机物理网卡模式（需提前 sudo setcap 'cap_net_raw,cap_sys_nice,cap_ipc_lock+ep' ./target/release/ecat-daemon）
./target/release/ecat-daemon \
  --config configs/topology/ax58100_bench.yaml \
  -i enp2s0 \
  --mock false \
  --port 18750 \
  --ephemeral-token-file .run/ecat-daemon.token
```

### 5.2 无 ROS 2 环境快速冒烟联调（Windows / Linux 通用）

```bash
python bridges/aim-bridge-ros2/ros2/aim_ecat_ros2_bridge/aim_ecat_ros2_bridge/client.py \
  --port 18750 \
  --token-file .run/ecat-daemon.token \
  --hz 50 \
  --samples 8 \
  --jog-topic /ecat/sn4587574/app1/write \
  --jog-cmd 800
```

### 5.3 编译并启动 ROS 2 桥接节点与 C++ 节点

```bash
source /opt/ros/$ROS_DISTRO/setup.bash

# 1. 编译 custom_msgs（27 个 .msg）与 aim_ecat_ros2_bridge
cd bridges/aim-bridge-ros2/ros2
colcon build --symlink-install
source install/setup.bash

# 2. 开启 DDS 网卡隔离（防止 DDS 多播进入 EtherCAT 网口）
export RMW_IMPLEMENTATION=rmw_cyclonedds_cpp
export CYCLONEDDS_URI="file://$(pwd)/aim_ecat_ros2_bridge/config/cyclonedds_isolated.xml"

# 3. 启动桥接节点
ros2 launch aim_ecat_ros2_bridge ecat_bridge.launch.py \
  daemon_port:=18750 \
  token_file:=/absolute/path/to/.run/ecat-daemon.token \
  telemetry_hz:=200
```

另开终端即可使用标准 ROS 2 工具或 [`examples/cpp_ros2_pkg`](../examples/cpp_ros2_pkg) 进行机器人调试：

```bash
ros2 topic list
ros2 topic echo /ecat/sn4587574/app1/read
ros2 topic echo /ecat/sn4587574/latency
ros2 topic pub -r 50 /ecat/sn4587574/app1/write custom_msgs/msg/WriteDJIMotor \
  "{enable: [1, 0, 0, 0], cmd: [500, 0, 0, 0]}"
ros2 service call /ecat/emergency_stop std_srvs/srv/Trigger "{}"
```

更多细节（FastDDS 配置、自定义环境变量密钥、QoS 参数）见 [`docs/ROS2_BRIDGE_zh.md`](ROS2_BRIDGE_zh.md)。

---

## 6. 实战四：运行与二次开发纯 Rust 步兵电控（`aim-ctrl-core` + `robot-infantry`）

若希望跳过 ROS 2、以最低时延直接用纯 Rust 编写 1 kHz 机器人控制程序，可参考 [`apps/robot-infantry`](../apps/robot-infantry) 与 [`crates/aim-ctrl-core`](../crates/aim-ctrl-core)：

```bash
# 运行内置步兵仿真演示（自动模拟遥控器切入 ManualChassisFollow 模式并闭环驱动麦轮底盘与云台）
./target/release/robot-infantry \
  --config configs/topology/ax58100_bench.yaml \
  --cycles 200 \
  --demo-drive

# Linux 真机运行（cycles=0 持续运行）
./target/release/robot-infantry \
  --config configs/topology/robot_full_example.yaml \
  -i enp2s0 \
  --mock false \
  --cycles 0
```

在自定义 Rust 工程中可直接复用：
- `aim_ctrl_core::PidController`（抗积分饱和、微分低通、`update_angle_rad` / `update_encoder_8192`）
- `aim_ctrl_core::MecanumKinematics` / `OmniKinematics` / `PowerLimiter`
- `aim_ecat_master::EcatMaster<MockBackend>` 或 Linux 下的 `aim_ecat_master::open_linux_raw_nic("enp2s0")`

---

## 7. 实战五：Python (`aim-ffi-py`)、C++ (`aim-ffi-c`) 与二进制 IPC 调用

### 7.1 Python 零依赖 `ctypes` 调用

确保已执行 `cargo build --release --workspace`（生成 `target/release/aim_ffi_c.dll` 或 `libaim_ffi_c.so`），直接运行：

```bash
python examples/python_motor_test/test_motor_ffi.py
```

### 7.2 C/C++ 原生链接 `aim-ffi-c`

头文件位于 [`bridges/aim-ffi-c/include/aim_ecat.h`](../bridges/aim-ffi-c/include/aim_ecat.h)，编译并运行示例：

```bash
cmake -S examples/cpp_ffi_demo -B examples/cpp_ffi_demo/build
cmake --build examples/cpp_ffi_demo/build
```

### 7.3 高速二进制 IPC（`aim-bridge-ipc`）

`aim-bridge-ipc` 提供带 `b"AIMI"` 魔数与 IEEE 802.3 CRC-32 校验的二进制帧编解码（`encode_frame` / `decode_frame` / `IpcDjiCommand`），并强制仅允许绑定/连接 `127.0.0.1`。

---

## 8. 实战六：STM32H750 / H723 + AX58100 纯 Rust 从站固件编译与烧录

1. **烧录 AX58100 SII EEPROM**：使用 `ecat-cli export-sii` 生成带 CRC-8 的 512B 镜像，通过 SOEM `eepromtool` 或 TwinCAT 写入 AX58100。
2. **交叉编译并烧录 MCU 固件**：

```bash
rustup target add thumbv7em-none-eabihf
cargo install probe-rs-tools

cd firmware/aim-h7-universal

# STM32H750VB (标准 80/80B)
cargo build --release
# STM32H750VB (Large PDO 80/112B)
cargo build --release --features large-pdo
# STM32H723ZG (标准 / Large PDO)
cargo build --release --no-default-features --features h723
cargo build --release --no-default-features --features h723,large-pdo

# 连接 ST-Link / DAPLink 一键烧录并查看 defmt 日志
cargo run --release
```

完整引脚定义（SPI1、FDCAN1/2、USART1/3、TIM1、I2C1、IWDG1）见 [`firmware/aim-h7-universal/README.md`](../firmware/aim-h7-universal/README.md)。

---

## 9. 手写与调优 `config.yaml` 关键规范

1. **顶层主站参数**（可选，缺省值兼容官方纯 `slaves:` 文件）：
   ```yaml
   interface: enp2s0          # 网卡名，默认 enp2s0
   cycle_us: 1000             # 周期 (微秒)，必须 > 0，1000 = 1 kHz
   watchdog_timeout_ms: 20    # 看门狗超时 (毫秒)，必须 > 0
   rt_cpu: 2                  # 可选：Linux 实时线程绑定核心号
   ```
2. **自定义 YAML 标签与严格溢出检查**：
   - 支持 `!uint8_t`、`!int8_t`、`!uint16_t`、`!int16_t`、`!uint32_t`、`!int32_t`、`!float`、`!std::string`（支持十六进制如 `!uint32_t 0x201`），超范围会直接报错而非静默截断。
3. **模块型号与 PDO 容量限制**：
   - `0x03`：`H750UniversalModule`（Tx ≤ 80B, Rx ≤ 80B, 固件 ≥ 8）
   - `0x04`：`H750UniversalModule (Large PDO V.)`（Tx ≤ 112B, Rx ≤ 80B, 固件 ≥ 8）
   - `0x05`：`HPM6E80UniversalModule`（Tx ≤ 80B, Rx ≤ 80B, 固件 ≥ 1）
4. **偏移参考**：全部 14 种任务的精确字节长度与偏移规范详见 [`docs/ax58100_pdo_map.md`](ax58100_pdo_map.md)。

---

## 10. 常见问题排查（FAQ）

| 现象 / 报错 | 原因分析 | 解决方法 |
| --- | --- | --- |
| `declared sdo_len (X) does not match compiled arg_buf length (Y)` | 手动增删任务参数后未同步更新 `sdo_len` | 将配置拖入 Web `TaskEditor` 重新导出，或将 `sdo_len` 改为 `Y` |
| `TxPDO range overflows H750UniversalModule limit (80 bytes)` | 单从站遥测字节超出标准版 80B 上限 | 在 `TaskEditor` 一键切换为 `H750 Large PDO V.`（`0x04`，112B），或拆分到第二个从站 |
| `failed to open AF_PACKET raw socket (need CAP_NET_RAW)` | Linux 下未授予可执行文件原始套接字权限 | 执行 `sudo setcap 'cap_net_raw,cap_sys_nice,cap_ipc_lock+ep' ./target/release/ecat-daemon` |
| `Authentication setup failed: missing auth token` | 启动 `ecat-daemon` 未提供鉴权密钥 | 传入 `--ephemeral-token-file .run/ecat-daemon.token` 或设置不少于 16 字符的 `AIM_ECAT_TOKEN` 环境变量 |
| `Watchdog tripped! Overriding all slaves with safe init outputs.` | 超过 `watchdog_timeout_ms` 未收到控制指令或心跳 | 检查控制节点是否在线；若仅作只读观测可在 `ecat-daemon` 传入 `--auto-kick-watchdog` 或在 ROS 2 节点设置 `heartbeat_hz:=50.0` |
| `Slave reconnected with different board SN; recovery rejected` | 热插拔重连时插入了不同硬件 SN 的从站板卡 | 安全防呆生效，请换回原板卡或更新 `config.yaml` 后重启主站 |
| ROS 2 联调时 EtherCAT 偶发丢帧或抖动增大 | DDS 多播发现包进入连接从站的物理网口 | 配置 `CYCLONEDDS_URI` 或 `FASTRTPS_DEFAULT_PROFILES_FILE` 使用仓库附带的隔离 XML |
| Windows PowerShell 运行 `npm` 报错 `running scripts is disabled` | 系统禁止执行 `npm.ps1` | 改用 `npm.cmd`（如 `npm.cmd run restart:prod`） |
