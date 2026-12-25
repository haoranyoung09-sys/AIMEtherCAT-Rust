//! Pure-Rust STM32H750 / STM32H723 + ASIX AX58100 Universal Module Firmware (`aim-h7-universal`).
//!
//! Architecture:
//! - `ecat_pdi_task`: Sole owner of `UniversalSlaveRuntime` (stored in `.bss`, zero `.data` Flash
//!   overhead); services AX58100 SPI PDI with interrupts enabled so CAN/UART/I2C IRQs never stall
//! - `fdcan_task` (pool=2): 1 Mbps classic CAN RX/TX bridging DJI, Damiao, LkTech, DD, HIPNUC IMU,
//!   SuperCap & CAN PMU via bounded async queues
//! - `rc_uart_task`: Dynamically reconfigurable USART1 RX (DMA1 on AXI SRAM) for DBUS/SBUS/VT13
//! - `pwm_dshot_task`: TIM1 4-channel OnBoard PWM & hardware TIM1_UP DMA DSHOT600 generator
//! - `ext_pwm_uart_task`: USART3 16-channel External UART PWM servo board transmitter
//! - `ms5837_i2c_task`: I2C1 MS5837-30BA PROM calibration + 2nd-order compensated depth/pressure
//! - `status_led_task`: Visual AL state heartbeat + liveness-bound Independent Watchdog (`IWDG`)

#![no_std]
#![no_main]

mod board;

use core::cell::UnsafeCell;
use core::mem::MaybeUninit;
use core::sync::atomic::{AtomicBool, AtomicU32, Ordering};

use aim_ax58100::{AlState, Ax58100Controller};
use aim_ecat_protocol::devices::sensors::Ms5837Osr;
use aim_ecat_protocol::pdo::AimModuleSpec;
use aim_slave_core::devices::{
    encode_dshot_dma_burst_4ch, ms5837_compensate, ms5837_conv_delay_ms, ms5837_crc4_valid,
    ms5837_d1_cmd, ms5837_d2_cmd,
};
use aim_slave_core::{
    CanBusId, CanFrame, DshotOutputFrame, ExternalPwmOutputFrame, PwmOutputFrame, RcProtocolMode,
    SlaveOutputs, UniversalSlaveRuntime,
};
use defmt::{error, info, warn};
use defmt_rtt as _;
use embassy_executor::Spawner;
use embassy_futures::select::{Either, select};
use embassy_stm32::can::{self, CanConfigurator, Frame};
use embassy_stm32::exti::ExtiInput;
use embassy_stm32::gpio::{Level, Output, OutputType, Pull, Speed};
use embassy_stm32::i2c::{self, I2c};
use embassy_stm32::spi::Spi;
use embassy_stm32::time::Hertz;
use embassy_stm32::timer::Channel;
use embassy_stm32::timer::simple_pwm::{PwmPin, SimplePwm};
use embassy_stm32::usart::{self, DataBits, Parity, StopBits, Uart, UartRx, UartTx};
use embassy_stm32::wdg::IndependentWatchdog;
use embassy_stm32::{bind_interrupts, peripherals};
use embassy_sync::blocking_mutex::raw::CriticalSectionRawMutex;
use embassy_sync::channel::Channel as AsyncChannel;
use embassy_sync::signal::Signal;
use embassy_time::{Duration, Ticker, Timer};
use embedded_can::Id;
use panic_probe as _;

bind_interrupts!(struct Irqs {
    FDCAN1_IT0 => can::IT0InterruptHandler<peripherals::FDCAN1>;
    FDCAN1_IT1 => can::IT1InterruptHandler<peripherals::FDCAN1>;
    FDCAN2_IT0 => can::IT0InterruptHandler<peripherals::FDCAN2>;
    FDCAN2_IT1 => can::IT1InterruptHandler<peripherals::FDCAN2>;
    USART1 => usart::InterruptHandler<peripherals::USART1>;
    USART3 => usart::InterruptHandler<peripherals::USART3>;
    I2C1_EV => i2c::EventInterruptHandler<peripherals::I2C1>;
    I2C1_ER => i2c::ErrorInterruptHandler<peripherals::I2C1>;
});

/// Single-owner `.bss` storage for `UniversalSlaveRuntime` (0 bytes of Flash `.data` overhead).
struct RuntimeSlot {
    claimed: AtomicBool,
    storage: UnsafeCell<MaybeUninit<UniversalSlaveRuntime>>,
}

// SAFETY: `claim_and_init` hands out `&'static mut UniversalSlaveRuntime` at most once
// via an atomic `swap(true)` guard, guaranteeing exclusive single-task ownership.
unsafe impl Sync for RuntimeSlot {}

impl RuntimeSlot {
    const fn new() -> Self {
        Self {
            claimed: AtomicBool::new(false),
            storage: UnsafeCell::new(MaybeUninit::uninit()),
        }
    }

    fn claim_and_init(&self, sn: u32, spec: AimModuleSpec) -> &'static mut UniversalSlaveRuntime {
        if self.claimed.swap(true, Ordering::AcqRel) {
            cortex_m::asm::udf();
        }
        // SAFETY: Guarded by `claimed` atomic flag; never aliased.
        unsafe { (*self.storage.get()).write(UniversalSlaveRuntime::new(sn, spec)) }
    }
}

static RUNTIME_SLOT: RuntimeSlot = RuntimeSlot::new();

/// Inbound peripheral telemetry queues drained by `ecat_pdi_task` without blocking interrupts.
static CAN_RX_QUEUE: AsyncChannel<CriticalSectionRawMutex, CanFrame, 64> = AsyncChannel::new();

enum RcRxFrame {
    Dbus([u8; 18]),
    Sbus([u8; 25]),
    Vt13([u8; 21]),
}

static RC_RX_SIGNAL: Signal<CriticalSectionRawMutex, RcRxFrame> = Signal::new();
static MS5837_SAMPLE_SIGNAL: Signal<CriticalSectionRawMutex, (u8, i32, i32)> = Signal::new();

/// Outbound CAN TX queues fed by the 1 kHz EtherCAT PDI task.
static CAN1_TX_QUEUE: AsyncChannel<CriticalSectionRawMutex, CanFrame, 32> = AsyncChannel::new();
static CAN2_TX_QUEUE: AsyncChannel<CriticalSectionRawMutex, CanFrame, 32> = AsyncChannel::new();

/// Latest actuator output & dynamic hardware reconfiguration signals.
static PWM_SIGNAL: Signal<CriticalSectionRawMutex, PwmOutputFrame> = Signal::new();
static DSHOT_SIGNAL: Signal<CriticalSectionRawMutex, DshotOutputFrame> = Signal::new();
static EXT_PWM_SIGNAL: Signal<CriticalSectionRawMutex, ExternalPwmOutputFrame> = Signal::new();
static RC_MODE_SIGNAL: Signal<CriticalSectionRawMutex, RcProtocolMode> = Signal::new();
static MS5837_OSR_SIGNAL: Signal<CriticalSectionRawMutex, Ms5837Osr> = Signal::new();

/// Current EtherCAT AL state broadcast for LED status indicator.
static AL_STATE_SIGNAL: Signal<CriticalSectionRawMutex, AlState> = Signal::new();

/// Monotonic heartbeat incremented by `ecat_pdi_task` and checked before feeding `IWDG`.
static ECAT_HEARTBEAT: AtomicU32 = AtomicU32::new(0);

fn build_rc_uart_config(mode: RcProtocolMode) -> usart::Config {
    let mut cfg = usart::Config::default();
    match mode {
        RcProtocolMode::Dbus => {
            cfg.baudrate = 100_000;
            cfg.data_bits = DataBits::DataBits8;
            cfg.parity = Parity::ParityEven;
            cfg.stop_bits = StopBits::STOP1;
        }
        RcProtocolMode::Sbus => {
            cfg.baudrate = 100_000;
            cfg.data_bits = DataBits::DataBits8;
            cfg.parity = Parity::ParityEven;
            cfg.stop_bits = StopBits::STOP2;
            cfg.invert_rx = true; // Native STM32H7 USART hardware RX inversion for SBUS
        }
        RcProtocolMode::Vt13 => {
            cfg.baudrate = 921_600;
            cfg.data_bits = DataBits::DataBits8;
            cfg.parity = Parity::ParityNone;
            cfg.stop_bits = StopBits::STOP1;
        }
    }
    cfg
}

#[embassy_executor::main]
async fn main(spawner: Spawner) {
    let p = embassy_stm32::init(board::build_rcc_config());
    let sn = board::read_hardware_sn();
    let spec = board::module_spec();

    info!(
        "AIMEtherCAT Pure-Rust Firmware Boot | MCU={} | Model={} (0x{:02X}) | SN={}",
        board::mcu_name(),
        spec.name,
        spec.product_code,
        sn
    );

    let runtime = RUNTIME_SLOT.claim_and_init(sn, spec);

    // 1. AX58100 SPI1 + CS# + EXTI IRQ
    let spi1 = Spi::new_blocking(p.SPI1, p.PA5, p.PA7, p.PA6, board::ax58100_spi_config());
    let esc_cs = Output::new(p.PA4, Level::High, Speed::VeryHigh);
    let esc_spi = board::Stm32EscSpi::new(spi1, esc_cs);
    let esc_irq = ExtiInput::new(p.PC4, p.EXTI4, Pull::Up);

    // 2. FDCAN1 (PD0/PD1) & FDCAN2 (PB12/PB13) at 1 Mbps classic CAN
    let mut can1_cfg = CanConfigurator::new(p.FDCAN1, p.PD0, p.PD1, Irqs);
    can1_cfg.set_bitrate(1_000_000);
    let can1 = can1_cfg.start(can::OperatingMode::NormalOperationMode);

    let mut can2_cfg = CanConfigurator::new(p.FDCAN2, p.PB12, p.PB13, Irqs);
    can2_cfg.set_bitrate(1_000_000);
    let can2 = can2_cfg.start(can::OperatingMode::NormalOperationMode);

    // 3. USART1 for RC receiver (DMA1 over AXI SRAM; defaults to DBUS 100k 8E1)
    let rc_uart = match Uart::new(
        p.USART1,
        p.PA10,
        p.PA9,
        Irqs,
        p.DMA1_CH0,
        p.DMA1_CH1,
        build_rc_uart_config(RcProtocolMode::Dbus),
    ) {
        Ok(u) => u,
        Err(_) => {
            error!("USART1 init failed");
            cortex_m::asm::udf();
        }
    };
    let (_rc_tx, rc_rx) = rc_uart.split();

    // 4. USART3 for External 16-channel PWM servo board (115200 8N1, DMA1 over AXI SRAM)
    let mut ext_pwm_cfg = usart::Config::default();
    ext_pwm_cfg.baudrate = 115_200;
    let ext_pwm_uart = match Uart::new(
        p.USART3,
        p.PD9,
        p.PD8,
        Irqs,
        p.DMA1_CH2,
        p.DMA1_CH3,
        ext_pwm_cfg,
    ) {
        Ok(u) => u,
        Err(_) => {
            error!("USART3 init failed");
            cortex_m::asm::udf();
        }
    };
    let (ext_pwm_tx, _ext_pwm_rx) = ext_pwm_uart.split();

    // 5. TIM1 4-channel OnBoard PWM & hardware TIM1_UP DMA DSHOT600 (DMA1_CH6 over AXI SRAM)
    let ch1 = PwmPin::new_ch1(p.PE9, OutputType::PushPull);
    let ch2 = PwmPin::new_ch2(p.PE11, OutputType::PushPull);
    let ch3 = PwmPin::new_ch3(p.PE13, OutputType::PushPull);
    let ch4 = PwmPin::new_ch4(p.PE14, OutputType::PushPull);
    let tim1_pwm = SimplePwm::new(
        p.TIM1,
        Some(ch1),
        Some(ch2),
        Some(ch3),
        Some(ch4),
        Hertz(50),
        Default::default(),
    );

    // 6. I2C1 for MS5837-30BA depth/pressure sensor (400 kHz, DMA1 over AXI SRAM)
    let i2c1 = I2c::new(
        p.I2C1,
        p.PB6,
        p.PB7,
        Irqs,
        p.DMA1_CH4,
        p.DMA1_CH5,
        Hertz(400_000),
        Default::default(),
    );

    // 7. Status LED + Independent Watchdog (500 ms hardware safety timeout)
    let led = Output::new(p.PC13, Level::High, Speed::Low);
    let mut wdg = IndependentWatchdog::new(p.IWDG1, 500_000);
    wdg.unleash();

    // Spawn all concurrent firmware tasks
    spawner.must_spawn(ecat_pdi_task(runtime, esc_spi, esc_irq));
    spawner.must_spawn(fdcan_task(CanBusId::Can1, can1));
    spawner.must_spawn(fdcan_task(CanBusId::Can2, can2));
    spawner.must_spawn(rc_uart_task(rc_rx));
    spawner.must_spawn(pwm_dshot_task(tim1_pwm, p.DMA1_CH6));
    spawner.must_spawn(ext_pwm_uart_task(ext_pwm_tx));
    spawner.must_spawn(ms5837_i2c_task(i2c1));
    spawner.must_spawn(status_led_task(led, wdg));
}

#[embassy_executor::task]
async fn ecat_pdi_task(
    rt: &'static mut UniversalSlaveRuntime,
    esc_spi: board::Stm32EscSpi<'static>,
    mut esc_irq: ExtiInput<'static>,
) {
    let mut controller = Ax58100Controller::new(esc_spi);
    loop {
        ECAT_HEARTBEAT.fetch_add(1, Ordering::Relaxed);
        match controller.init() {
            Ok((esc_type, esc_rev, ram_kb)) => {
                info!(
                    "AX58100 detected: type=0x{:02X}, rev=0x{:02X}, ram={}KB",
                    esc_type, esc_rev, ram_kb
                );
                break;
            }
            Err(_) => {
                warn!("AX58100 not responding over SPI1; retrying in 200ms...");
                Timer::after(Duration::from_millis(200)).await;
            }
        }
    }

    let mut outputs = SlaveOutputs::new();
    let mut ticker = Ticker::every(Duration::from_micros(1000));
    let mut last_cfg_gen: u32 = 0;
    let mut warned_can3 = false;

    loop {
        // Wake immediately on AX58100 IRQ/SYNC0 edge, or fall back to 1 kHz periodic service
        let _ = select(esc_irq.wait_for_falling_edge(), ticker.next()).await;
        ECAT_HEARTBEAT.fetch_add(1, Ordering::Relaxed);

        // Drain inbound peripheral telemetry before polling ESC (zero global interrupt masking)
        while let Ok(frame) = CAN_RX_QUEUE.try_receive() {
            rt.on_can_rx(&frame);
        }
        if let Some(rc_frame) = RC_RX_SIGNAL.try_take() {
            match rc_frame {
                RcRxFrame::Dbus(raw18) => {
                    let _ = rt.on_dbus_rx(&raw18);
                }
                RcRxFrame::Sbus(raw25) => {
                    let _ = rt.on_sbus_rx(&raw25);
                }
                RcRxFrame::Vt13(raw21) => {
                    let _ = rt.on_vt13_rx(&raw21);
                }
            }
        }
        if let Some((i2c_id, temp_c100, press_mbar10)) = MS5837_SAMPLE_SIGNAL.try_take() {
            rt.on_ms5837_sample(i2c_id, temp_c100, press_mbar10);
        }

        // Run SPI PDI poll with all Cortex-M interrupts enabled
        let poll_res = controller.poll(rt, &mut outputs);
        let cur_gen = rt.config_generation();
        if cur_gen != last_cfg_gen {
            last_cfg_gen = cur_gen;
            let profile = rt.peripheral_profile();
            if let Some(rc_mode) = profile.rc_mode {
                RC_MODE_SIGNAL.signal(rc_mode);
            }
            if let Some(ms_cfg) = profile.ms5837 {
                MS5837_OSR_SIGNAL.signal(ms_cfg.osr_id);
            }
        }

        match poll_res {
            Ok(res) => {
                if res.state_changed {
                    info!("EtherCAT AL state -> {}", res.al_state as u8);
                    AL_STATE_SIGNAL.signal(res.al_state);
                }
                if res.watchdog_expired {
                    warn!("AX58100 PDI Watchdog expired; fail-safe outputs applied");
                }
            }
            Err(_) => {
                error!("AX58100 SPI PDI error during poll");
                continue;
            }
        }

        if outputs.reboot_requested {
            warn!("Master requested slave reboot (master_status=1); resetting MCU");
            Timer::after(Duration::from_millis(5)).await;
            cortex_m::peripheral::SCB::sys_reset();
        }

        for &frame in outputs.can_frames() {
            match frame.bus {
                CanBusId::Can1 => {
                    let _ = CAN1_TX_QUEUE.try_send(frame);
                }
                CanBusId::Can2 => {
                    let _ = CAN2_TX_QUEUE.try_send(frame);
                }
                CanBusId::Can3 => {
                    if !warned_can3 {
                        warned_can3 = true;
                        warn!("CAN3 bus is not initialized on this board; dropping CAN3 frame");
                    }
                }
            }
        }
        for &pwm in outputs.pwm_frames() {
            PWM_SIGNAL.signal(pwm);
        }
        for &dshot in outputs.dshot_frames() {
            DSHOT_SIGNAL.signal(dshot);
        }
        for &ext in outputs.ext_pwm_frames() {
            EXT_PWM_SIGNAL.signal(ext);
        }
    }
}

#[embassy_executor::task(pool_size = 2)]
async fn fdcan_task(bus: CanBusId, mut can: can::Can<'static>) {
    let tx_queue = match bus {
        CanBusId::Can1 => &CAN1_TX_QUEUE,
        CanBusId::Can2 | CanBusId::Can3 => &CAN2_TX_QUEUE,
    };

    loop {
        match select(can.read(), tx_queue.receive()).await {
            Either::First(Ok(envelope)) => {
                let raw_frame = envelope.frame;
                let (id, extended) = match raw_frame.id() {
                    Id::Standard(std_id) => (u32::from(std_id.as_raw()), false),
                    Id::Extended(ext_id) => (ext_id.as_raw(), true),
                };
                let mut data = [0u8; 8];
                let payload = raw_frame.data();
                let len = payload.len().min(8);
                data[..len].copy_from_slice(&payload[..len]);

                let frame = CanFrame {
                    bus,
                    id,
                    extended,
                    len: len as u8,
                    data,
                };
                let _ = CAN_RX_QUEUE.try_send(frame);
            }
            Either::First(Err(_)) => {}
            Either::Second(tx_frame) => {
                let len = (tx_frame.len as usize).min(8);
                if tx_frame.extended {
                    if let Ok(hw_frame) = Frame::new_extended(tx_frame.id, &tx_frame.data[..len]) {
                        let _ = can.write(&hw_frame).await;
                    }
                } else if let Ok(hw_frame) =
                    Frame::new_standard(tx_frame.id as u16, &tx_frame.data[..len])
                {
                    let _ = can.write(&hw_frame).await;
                }
            }
        }
    }
}

#[embassy_executor::task]
async fn rc_uart_task(mut rx: UartRx<'static, embassy_stm32::mode::Async>) {
    let mut buf = [0u8; 32];
    loop {
        match select(rx.read_until_idle(&mut buf), RC_MODE_SIGNAL.wait()).await {
            Either::First(Ok(18)) => {
                let mut raw18 = [0u8; 18];
                raw18.copy_from_slice(&buf[..18]);
                RC_RX_SIGNAL.signal(RcRxFrame::Dbus(raw18));
            }
            Either::First(Ok(25)) => {
                let mut raw25 = [0u8; 25];
                raw25.copy_from_slice(&buf[..25]);
                RC_RX_SIGNAL.signal(RcRxFrame::Sbus(raw25));
            }
            Either::First(Ok(21)) => {
                let mut raw21 = [0u8; 21];
                raw21.copy_from_slice(&buf[..21]);
                RC_RX_SIGNAL.signal(RcRxFrame::Vt13(raw21));
            }
            Either::First(_) => {}
            Either::Second(mode) => {
                if rx.set_config(&build_rc_uart_config(mode)).is_ok() {
                    info!("USART1 dynamically reconfigured for RC mode");
                }
            }
        }
    }
}

#[embassy_executor::task]
async fn pwm_dshot_task(
    mut pwm: SimplePwm<'static, peripherals::TIM1>,
    mut tim1_up_dma: peripherals::DMA1_CH6,
) {
    let channels = [Channel::Ch1, Channel::Ch2, Channel::Ch3, Channel::Ch4];
    for &ch in &channels {
        pwm.channel(ch).enable();
        pwm.channel(ch).set_duty_cycle(0);
    }

    let mut current_period_us: u16 = 20_000;
    let mut dshot_mode = false;

    loop {
        match select(PWM_SIGNAL.wait(), DSHOT_SIGNAL.wait()).await {
            Either::First(frame) => {
                if dshot_mode
                    || (frame.pwm_period_us > 0 && frame.pwm_period_us != current_period_us)
                {
                    dshot_mode = false;
                    current_period_us = frame.pwm_period_us.max(1);
                    let freq_hz = (1_000_000u32 / u32::from(current_period_us)).max(1);
                    pwm.set_frequency(Hertz(freq_hz));
                }
                let max_duty = u32::from(pwm.max_duty_cycle());
                let period = u32::from(current_period_us.max(1));
                for (idx, &ch) in channels.iter().enumerate() {
                    let pulse_us = u32::from(frame.channels[idx]).min(period);
                    let duty = ((u64::from(pulse_us) * u64::from(max_duty)) / u64::from(period))
                        .min(u64::from(u16::MAX)) as u16;
                    pwm.channel(ch).set_duty_cycle(duty);
                }
            }
            Either::Second(dshot) => {
                if !dshot_mode {
                    dshot_mode = true;
                    // DSHOT600 carrier = 600 kHz (1.667 us bit cell); idle LOW between frames
                    pwm.set_frequency(Hertz(600_000));
                    for &ch in &channels {
                        pwm.channel(ch).set_duty_cycle(0);
                    }
                }
                let arr = pwm.max_duty_cycle();
                // 4-channel interleaved 18-slot CCR waveform (16 bits + 2 reset-low slots)
                let burst = encode_dshot_dma_burst_4ch(dshot.packets, arr);
                // Transmit hardware-timed 600 kHz DMA burst per channel (~30 us each = ~120 us total)
                for (ch_idx, &ch) in channels.iter().enumerate() {
                    let mut ch_slots = [0u16; 18];
                    for (slot, dst) in ch_slots.iter_mut().enumerate() {
                        *dst = burst[slot * 4 + ch_idx];
                    }
                    pwm.waveform_up(&mut tim1_up_dma, ch, &ch_slots).await;
                }
            }
        }
    }
}

#[embassy_executor::task]
async fn ext_pwm_uart_task(mut tx: UartTx<'static, embassy_stm32::mode::Async>) {
    let mut wire = [0u8; 40];
    loop {
        let frame = EXT_PWM_SIGNAL.wait().await;
        let len = frame.encode_uart_frame(&mut wire);
        if len > 0 {
            let _ = tx.write(&wire[..len]).await;
        }
    }
}

#[embassy_executor::task]
async fn ms5837_i2c_task(mut i2c: I2c<'static, embassy_stm32::mode::Async>) {
    const MS5837_ADDR: u8 = 0x76;
    const CMD_RESET: u8 = 0x1E;
    const CMD_ADC_READ: u8 = 0x00;

    // Wait briefly for power rail stabilization
    Timer::after(Duration::from_millis(20)).await;
    if i2c.write(MS5837_ADDR, &[CMD_RESET]).await.is_err() {
        return;
    }
    Timer::after(Duration::from_millis(10)).await;

    let mut prom = [0u16; 7];
    for (idx, word) in prom.iter_mut().enumerate() {
        let cmd = 0xA0u8 + (idx as u8) * 2;
        let mut raw = [0u8; 2];
        if i2c.write_read(MS5837_ADDR, &[cmd], &mut raw).await.is_err() {
            return;
        }
        *word = u16::from_be_bytes(raw);
    }
    if !ms5837_crc4_valid(&prom) {
        warn!("MS5837-30BA PROM CRC4 mismatch; disabling I2C1 depth sensor task");
        return;
    }
    info!("MS5837-30BA detected on I2C1 (CRC4 OK)");

    let mut osr = Ms5837Osr::Osr4096;
    let mut adc = [0u8; 3];
    loop {
        if let Some(new_osr) = MS5837_OSR_SIGNAL.try_take() {
            osr = new_osr;
        }
        let wait_ms = ms5837_conv_delay_ms(osr);
        if i2c.write(MS5837_ADDR, &[ms5837_d1_cmd(osr)]).await.is_ok() {
            Timer::after(Duration::from_millis(wait_ms)).await;
            if i2c
                .write_read(MS5837_ADDR, &[CMD_ADC_READ], &mut adc)
                .await
                .is_ok()
            {
                let d1 = ((adc[0] as u32) << 16) | ((adc[1] as u32) << 8) | (adc[2] as u32);
                if i2c.write(MS5837_ADDR, &[ms5837_d2_cmd(osr)]).await.is_ok() {
                    Timer::after(Duration::from_millis(wait_ms)).await;
                    if i2c
                        .write_read(MS5837_ADDR, &[CMD_ADC_READ], &mut adc)
                        .await
                        .is_ok()
                    {
                        let d2 = ((adc[0] as u32) << 16) | ((adc[1] as u32) << 8) | (adc[2] as u32);
                        let (temp_c100, press_mbar10) = ms5837_compensate(&prom, d1, d2);
                        MS5837_SAMPLE_SIGNAL.signal((1, temp_c100, press_mbar10));
                    }
                }
            }
        }
        Timer::after(Duration::from_millis(5)).await;
    }
}

#[embassy_executor::task]
async fn status_led_task(
    mut led: Output<'static>,
    mut wdg: IndependentWatchdog<'static, peripherals::IWDG1>,
) {
    let mut state = AlState::Init;
    let mut last_hb = ECAT_HEARTBEAT.load(Ordering::Relaxed);
    loop {
        if let Some(new_state) = AL_STATE_SIGNAL.try_take() {
            state = new_state;
        }
        // Only pet the hardware IWDG when `ecat_pdi_task` has made forward progress
        let cur_hb = ECAT_HEARTBEAT.load(Ordering::Relaxed);
        if cur_hb != last_hb {
            last_hb = cur_hb;
            wdg.pet();
        }
        match state {
            AlState::Op => {
                led.set_low();
                Timer::after(Duration::from_millis(100)).await;
            }
            AlState::SafeOp => {
                led.toggle();
                Timer::after(Duration::from_millis(100)).await;
            }
            _ => {
                led.toggle();
                Timer::after(Duration::from_millis(250)).await;
            }
        }
    }
}
