# AIMEtherCAT-Rust ROS 2 桥接实战指南

本文介绍如何使用 `ecat-daemon`（Rust 1 kHz 实时主站守护进程）与 `aim_ecat_ros2_bridge`（ROS 2 节点）进行机器人联调，兼容 **ROS 2 Humble / Iron / Jazzy**。

---

## 1. 架构设计（实时隔离 + 127.0.0.1 强制鉴权）

```text
┌─────────────────────────────────────────────┐
│        ecat-daemon (Rust Release)           │
│  ┌───────────────────────────────────────┐  │
│  │ 1 kHz RT 线程 (SCHED_FIFO / rt_cpu)   │  │
│  │ EcatMaster + Watchdog + DoubleBuffer  │  │
│  └───────────────▲───────────────────────┘  │
│                  │ 无锁双缓冲 / 有界通道     │
│  ┌───────────────▼───────────────────────┐  │
│  │ 127.0.0.1:18750 NDJSON 桥接服务       │  │
│  │ (强制 Token 鉴权 · 严禁 0.0.0.0 暴露) │  │
│  └───────────────▲───────────────────────┘  │
└──────────────────┼──────────────────────────┘
                   │ 127.0.0.1 TCP (TCP_NODELAY)
┌──────────────────▼──────────────────────────┐
│     aim_ecat_ros2_bridge (ROS 2 rclpy)      │
│  · 自动按拓扑 Manifest 创建全部 Pub / Sub   │
│  · 发布 /ecat/sn<SN>/latency, IMU, Read*    │
│  · 订阅 Write* 控制指令并转发给 ecat-daemon │
│  · 提供 /ecat/emergency_stop 急停服务       │
└──────────────────┬──────────────────────────┘
                   │ ROS 2 DDS (lo / 独立调试网卡)
           上层控制节点 / RViz2 / rqt / Foxglove
```

核心优势：
- **实时性无干扰**：ROS 2 DDS 发现包、Python/C++ 回调抖动不会阻塞 1 kHz EtherCAT 主站循环。
- **看门狗安全保护**：ROS 2 节点断开或控制回路停发指令时，`ecat-daemon` 内置看门狗自动将所有电机置零停机。
- **安全合规**：严格锁定 `127.0.0.1` 监听且强制至少 16 位 Token 鉴权（禁止无鉴权裸奔）。

---

## 2. 编译 Rust 生产版本并启动 `ecat-daemon`

```bash
# 1. 运行全部测试并编译 Release 生产产物
cargo test --workspace
cargo build --release --workspace

# 2. 启动 ecat-daemon（自动生成 256-bit 临时会话 Token 写入 .run/ecat-daemon.token）
./target/release/ecat-daemon \
  --config configs/topology/robot_full_example.yaml \
  --backend firmware-sim \
  --port 18750 \
  --ephemeral-token-file .run/ecat-daemon.token
```

> [!TIP]
> 也可以通过环境变量传入自定义密钥（不少于 16 字符，严禁硬编码到代码或提交到 Git）：
> ```bash
> export AIM_ECAT_TOKEN="$(openssl rand -hex 32)"
> ./target/release/ecat-daemon --config configs/topology/ax58100_bench.yaml --port 18750
> ```

---

## 3. 无 ROS 2 环境下的快速联调（Windows / Linux 通用）

`aim_ecat_ros2_bridge/client.py` 仅依赖 Python 标准库，可直接在 Windows/Linux 下验证 `ecat-daemon` 鉴权、拓扑清单、遥测流与电机点动：

```bash
python bridges/aim-bridge-ros2/ros2/aim_ecat_ros2_bridge/aim_ecat_ros2_bridge/client.py \
  --port 18750 \
  --token-file .run/ecat-daemon.token \
  --hz 50 \
  --samples 5 \
  --jog-topic /ecat/sn4587574/app1/write \
  --jog-cmd 800
```

---

## 4. 在 Ubuntu + ROS 2 中编译并启动桥接节点

### 4.1 使用 `colcon` 编译 `custom_msgs` 与 `aim_ecat_ros2_bridge`

```bash
source /opt/ros/$ROS_DISTRO/setup.bash
cd bridges/aim-bridge-ros2/ros2
colcon build --symlink-install
source install/setup.bash
```

### 4.2 配置 DDS 网卡隔离（真机强烈推荐）

> [!WARNING]
> 确保 ROS 2 DDS 发现包与多播流量**不会**进入连接 EtherCAT 从站的物理网口（例如 `enp2s0`），否则会导致周期抖动或偶发 WKC 丢帧。

- **CycloneDDS**：
  ```bash
  export RMW_IMPLEMENTATION=rmw_cyclonedds_cpp
  export CYCLONEDDS_URI="file://$(pwd)/aim_ecat_ros2_bridge/config/cyclonedds_isolated.xml"
  ```
- **FastDDS**：
  ```bash
  export RMW_IMPLEMENTATION=rmw_fastrtps_cpp
  export FASTRTPS_DEFAULT_PROFILES_FILE="$(pwd)/aim_ecat_ros2_bridge/config/fastdds_isolated.xml"
  ```

### 4.3 启动 ROS 2 桥接节点

```bash
ros2 launch aim_ecat_ros2_bridge ecat_bridge.launch.py \
  daemon_port:=18750 \
  token_file:=/absolute/path/to/.run/ecat-daemon.token \
  telemetry_hz:=200
```

启动后将自动按 `config.yaml` 注册全部话题与急停服务：

```bash
# 查看自动生成的话题列表
ros2 topic list

# 实时查看 DJI 电机 / IMU / 延迟反馈
ros2 topic echo /ecat/sn4587574/app1/read
ros2 topic echo /ecat/sn4587574/app2/read
ros2 topic echo /ecat/sn4587574/latency

# 下发单次 DJI 电机点动指令
ros2 topic pub -r 50 /ecat/sn4587574/app1/write custom_msgs/msg/WriteDJIMotor \
  "{enable: [1, 0, 0, 0], cmd: [500, 0, 0, 0]}"

# 触发全局急停（所有从站执行器立即安全归零）
ros2 service call /ecat/emergency_stop std_srvs/srv/Trigger "{}"
```

---

## 5. Linux 硬实时权限配置（可选）

`crates/aim-ecat-master/src/realtime.rs` 已内置 Linux `mlockall`、`sched_setaffinity` 与 `SCHED_FIFO`（默认优先级 49，低于网卡中断优先级）。在真机 Ubuntu 上可授予可执行文件对应能力，避免使用 `root` 运行：

```bash
sudo setcap 'cap_sys_nice,cap_ipc_lock,cap_net_raw+ep' ./target/release/ecat-daemon
```
