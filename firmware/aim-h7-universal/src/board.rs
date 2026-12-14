//! Board Support Package (BSP) for AIM Universal Modules:
//! - `h750`: STM32H750VBTx @ 480 MHz (`EcatV2_AX58100_H750_Universal`)
//! - `h723`: STM32H723ZGTx @ 550 MHz (`EcatV2_AX58100_H723_Universal`)
//!
//! All board-specific pins, clocks, SPI CS# framing, and hardware UID -> SN derivation live here.
//! To adapt a custom PCB revision, update the peripheral assignments in [`init_board`] only.

use aim_ax58100::{EscSpiBus, SpiSegment};
use aim_ecat_protocol::pdo::AimModuleSpec;
use embassy_stm32::gpio::Output;
use embassy_stm32::mode::Blocking;
use embassy_stm32::rcc::{
    AHBPrescaler, APBPrescaler, Hse, HseMode, Pll, PllDiv, PllMul, PllPreDiv, PllSource,
    SupplyConfig, Sysclk, VoltageScale, mux,
};
use embassy_stm32::spi::{self, Spi};
use embassy_stm32::time::Hertz;
use embassy_stm32::{Config, uid};

/// Default Pinout Reference (editable in `main.rs` / `board.rs` to match your PCB schematic):
///
/// | Function          | Peripheral | Pins (Default)                 | Notes                         |
/// | ----------------- | ---------- | ------------------------------ | ----------------------------- |
/// | AX58100 SPI PDI   | `SPI1`     | `PA5`(SCK), `PA6`(MISO), `PA7`(MOSI), `PA4`(CS#) | Mode 3, 20 MHz, MSB |
/// | AX58100 IRQ/SYNC0 | `EXTI4`    | `PC4`                          | Falling edge trigger          |
/// | FDCAN Bus 1       | `FDCAN1`   | `PD0`(RX), `PD1`(TX)           | 1 Mbps classic CAN (80 MHz)   |
/// | FDCAN Bus 2       | `FDCAN2`   | `PB12`(RX), `PB13`(TX)         | 1 Mbps classic CAN (80 MHz)   |
/// | RC Receiver UART  | `USART1`   | `PA9`(TX), `PA10`(RX)          | DBUS/SBUS (100k) / VT13 (921k)|
/// | Ext Servo PWM     | `USART3`   | `PD8`(TX), `PD9`(RX)           | 16-ch UART servo board        |
/// | OnBoard 4-ch PWM  | `TIM1`     | `PE9`, `PE11`, `PE13`, `PE14`  | Configurable period & pulse   |
/// | MS5837-30BA I2C   | `I2C1`     | `PB6`(SCL), `PB7`(SDA)         | 400 kHz Fast-Mode I2C         |
/// | Status LED        | `GPIO`     | `PC13`                         | Active-low heartbeat          |

/// Select the compile-time AIM Universal Module identity specification (`0x03` vs `0x04`).
pub const fn module_spec() -> AimModuleSpec {
    #[cfg(feature = "large-pdo")]
    {
        AimModuleSpec::H750_UNIVERSAL_LARGE_PDO
    }
    #[cfg(not(feature = "large-pdo"))]
    {
        AimModuleSpec::H750_UNIVERSAL
    }
}

/// Human-readable MCU variant tag for defmt boot banner.
pub const fn mcu_name() -> &'static str {
    #[cfg(feature = "h723")]
    {
        "STM32H723ZG (550 MHz)"
    }
    #[cfg(not(feature = "h723"))]
    {
        "STM32H750VB (480 MHz)"
    }
}

/// Build the STM32H7 RCC clock tree configuration:
/// - External 25 MHz crystal (`HSE`)
/// - `h750`: PLL1P = 480 MHz SYSCLK, 240 MHz HCLK, 120 MHz APB, PLL1Q = 80 MHz FDCAN
/// - `h723`: PLL1P = 550 MHz SYSCLK, 275 MHz HCLK, 137.5 MHz APB, PLL1Q = 55 MHz / PLL2Q = 80 MHz FDCAN
pub fn build_rcc_config() -> Config {
    let mut cfg = Config::default();
    cfg.rcc.supply_config = SupplyConfig::LDO;
    cfg.rcc.voltage_scale = VoltageScale::Scale0;
    cfg.rcc.hse = Some(Hse {
        freq: Hertz(25_000_000),
        mode: HseMode::Oscillator,
    });

    #[cfg(feature = "h750")]
    {
        // 25 MHz / 5 = 5 MHz -> * 192 = 960 MHz VCO
        // PLL1P = 960 / 2 = 480 MHz SYSCLK
        // PLL1Q = 960 / 12 = 80 MHz FDCAN kernel clock
        cfg.rcc.pll1 = Some(Pll {
            source: PllSource::HSE,
            prediv: PllPreDiv::DIV5,
            mul: PllMul::MUL192,
            divp: Some(PllDiv::DIV2),
            divq: Some(PllDiv::DIV12),
            divr: None,
        });
        cfg.rcc.sys = Sysclk::PLL1_P;
        cfg.rcc.ahb_pre = AHBPrescaler::DIV2; // 240 MHz
        cfg.rcc.apb1_pre = APBPrescaler::DIV2; // 120 MHz
        cfg.rcc.apb2_pre = APBPrescaler::DIV2; // 120 MHz
        cfg.rcc.apb3_pre = APBPrescaler::DIV2; // 120 MHz
        cfg.rcc.apb4_pre = APBPrescaler::DIV2; // 120 MHz
        cfg.rcc.mux.fdcansel = mux::Fdcansel::PLL1_Q;
    }

    #[cfg(feature = "h723")]
    {
        // 25 MHz / 5 = 5 MHz -> * 110 = 550 MHz VCO
        // PLL1P = 550 / 1 = 550 MHz SYSCLK
        // PLL2Q = (25 / 5 * 80) / 5 = 80 MHz dedicated FDCAN kernel clock
        cfg.rcc.pll1 = Some(Pll {
            source: PllSource::HSE,
            prediv: PllPreDiv::DIV5,
            mul: PllMul::MUL110,
            divp: Some(PllDiv::DIV1),
            divq: Some(PllDiv::DIV5),
            divr: None,
        });
        cfg.rcc.pll2 = Some(Pll {
            source: PllSource::HSE,
            prediv: PllPreDiv::DIV5,
            mul: PllMul::MUL80,
            divp: None,
            divq: Some(PllDiv::DIV5),
            divr: None,
        });
        cfg.rcc.sys = Sysclk::PLL1_P;
        cfg.rcc.ahb_pre = AHBPrescaler::DIV2; // 275 MHz
        cfg.rcc.apb1_pre = APBPrescaler::DIV2; // 137.5 MHz
        cfg.rcc.apb2_pre = APBPrescaler::DIV2; // 137.5 MHz
        cfg.rcc.apb3_pre = APBPrescaler::DIV2; // 137.5 MHz
        cfg.rcc.apb4_pre = APBPrescaler::DIV2; // 137.5 MHz
        cfg.rcc.mux.fdcansel = mux::Fdcansel::PLL2_Q;
    }

    cfg
}

/// Derive a stable 32-bit board Serial Number (`sn<N>` for CoE `0x1018:04`) from the STM32H7 96-bit hardware UID.
pub fn read_hardware_sn() -> u32 {
    let raw = uid::uid();
    let w0 = u32::from_le_bytes([raw[0], raw[1], raw[2], raw[3]]);
    let w1 = u32::from_le_bytes([raw[4], raw[5], raw[6], raw[7]]);
    let w2 = u32::from_le_bytes([raw[8], raw[9], raw[10], raw[11]]);
    let mixed = w0 ^ w1.rotate_left(11) ^ w2.rotate_right(7);
    if mixed == 0 { 1 } else { mixed }
}

/// Build SPI1 configuration for the ASIX AX58100 (Mode 3: CPOL=1, CPHA=1, 20 MHz, MSB first).
pub fn ax58100_spi_config() -> spi::Config {
    let mut cfg = spi::Config::default();
    cfg.mode = spi::MODE_3;
    cfg.frequency = Hertz(20_000_000);
    cfg
}

/// Zero-overhead `CS#`-framed SPI bus adapter connecting `embassy_stm32::spi::Spi` to [`aim_ax58100`].
pub struct Stm32EscSpi<'d> {
    spi: Spi<'d, Blocking>,
    cs: Output<'d>,
}

impl<'d> Stm32EscSpi<'d> {
    pub fn new(spi: Spi<'d, Blocking>, mut cs: Output<'d>) -> Self {
        cs.set_high();
        Self { spi, cs }
    }
}

impl EscSpiBus for Stm32EscSpi<'_> {
    type Error = spi::Error;

    fn transaction(&mut self, segments: &mut [SpiSegment<'_>]) -> Result<(), Self::Error> {
        self.cs.set_low();
        let mut res = Ok(());
        for seg in segments.iter_mut() {
            res = match seg {
                SpiSegment::Write(tx) => self.spi.blocking_write(tx),
                SpiSegment::Transfer(rx, tx) => self.spi.blocking_transfer(rx, tx),
            };
            if res.is_err() {
                break;
            }
        }
        self.cs.set_high();
        res
    }
}
