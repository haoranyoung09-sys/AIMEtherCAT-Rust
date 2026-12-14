# `aim-h7-universal` — STM32H750 / STM32H723 + AX58100 纯 Rust EtherCAT 从站固件

面向 AIMEtherCAT 生态的纯 Rust（`#![no_std]` + `Embassy`）STM32H7 通用从站固件，直接复用主站同源协议库 `aim-ecat-protocol`、硬件无关任务引擎 `aim-slave-core` 以及纯 Rust AX58100 SPI PDI/CoE 从站栈 `aim-ax58100`（无需 C 代码或闭源 Beckhoff SSC）。

## 特性与芯片切换

通过 Cargo Feature 切换目标芯片与 PDO 规格：

| 构建目标 | 命令 | 实测 Flash / RAM 占用 | 说明 |
| --- | --- | --- | --- |
| **STM32H750VB (标准 80B/80B)** | `cargo build --release` | **98.52 KB** / 128 KB Flash · **17.02 KB** / 128 KB DTCM | 默认启用 `h750`，480 MHz (`memory-h750.x`)，`ProductCode = 0x03` |
| **STM32H750VB (大 PDO 80B/112B)** | `cargo build --release --features large-pdo` | **98.53 KB** / 128 KB Flash · **17.02 KB** / 128 KB DTCM | 启用 `h750 + large-pdo`，`ProductCode = 0x04` |
| **STM32H723ZG (标准 80B/80B)** | `cargo build --release --no-default-features --features h723` | **98.78 KB** / 1024 KB Flash · **17.02 KB** / 128 KB DTCM | 550 MHz (`memory-h723.x`)，`ProductCode = 0x03` |
| **STM32H723ZG (大 PDO 80B/112B)** | `cargo build --release --no-default-features --features h723,large-pdo` | **98.79 KB** / 1024 KB Flash · **17.02 KB** / 128 KB DTCM | 550 MHz，大 PDO `ProductCode = 0x04` |

## 环境准备（首次交叉编译与烧录）

```bash
# 1. 安装 Cortex-M7F 硬件浮点目标
rustup target add thumbv7em-none-eabihf

# 2. 安装 probe-rs（支持 ST-Link / DAPLink / J-Link 烧录与 defmt RTT 实时日志）
cargo install probe-rs-tools

# 3. 编译并烧录到 STM32H750VBTx（需在联网环境拉取 embassy-stm32 等依赖）
cd firmware/aim-h7-universal
cargo run --release

# 或烧录到 STM32H723ZGTx
cargo run --release --no-default-features --features h723 \
  --config 'target.thumbv7em-none-eabihf.runner="probe-rs run --chip STM32H723ZGTx"'
```

## 默认板级引脚分配（集中定义在 `src/board.rs` 与 `src/main.rs`）

如需适配具体 PCB 版本，只需修改 [src/board.rs](src/board.rs) 和 [src/main.rs](src/main.rs) 中的外设引脚绑定：

| 功能 | 外设 | 默认引脚 | 参数 |
| --- | --- | --- | --- |
| AX58100 SPI PDI | `SPI1` | `PA5`(SCK), `PA6`(MISO), `PA7`(MOSI), `PA4`(CS#) | Mode 3, 20 MHz, MSB |
| AX58100 IRQ / SYNC0 | `EXTI4` | `PC4` | 下降沿触发 |
| CAN 总线 1 | `FDCAN1` | `PD0`(RX), `PD1`(TX) | 1 Mbps (80 MHz 时钟源) |
| CAN 总线 2 | `FDCAN2` | `PB12`(RX), `PB13`(TX) | 1 Mbps (80 MHz 时钟源) |
| 遥控器接收 | `USART1` | `PA9`(TX), `PA10`(RX) | DBUS / SBUS / VT13 |
| 外置 16 路舵机板 | `USART3` | `PD8`(TX), `PD9`(RX) | 115200 8N1 |
| 板载 4 路 PWM / DSHOT | `TIM1` | `PE9`, `PE11`, `PE13`, `PE14` | 动态周期 / 脉宽 |
| MS5837-30BA 深度气压计 | `I2C1` | `PB6`(SCL), `PB7`(SDA) | 400 kHz Fast-Mode |
| 状态指示灯 & 看门狗 | `PC13` / `IWDG1` | `PC13` | 500 ms 独立硬件看门狗 |

## 宿主机全闭环验证（无需硬件）

在仓库根目录运行：

```bash
cargo test
```

会自动执行 `firmware/aim-ax58100/tests/master_slave_loopback.rs`，将真实 Rust 主站 `EcatMaster` 直接接入 `Ax58100Controller`（ET1100 SPI 仿真器）与 `UniversalSlaveRuntime`，完成 SDO 读取 SN/固件版本、写入 `sdo_len`、逐字节 PDO 参数握手、1 kHz 电机/IMU/RC 闭环控制以及 PDI 看门狗断线保护全流程验证。
