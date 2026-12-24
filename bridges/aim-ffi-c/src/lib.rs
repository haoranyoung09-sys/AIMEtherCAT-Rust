//! Safe C ABI (`aim-ffi-c`) exposing `aim-ecat-master` to C/C++ and Python `ctypes`.
//!
//! Safety guarantees at the FFI boundary:
//! - Every `extern "C"` entry point wraps execution in `std::panic::catch_unwind` so panics
//!   never unwind across the C ABI.
//! - [`AimMasterHandle`] synchronizes access through an internal [`Mutex`] so concurrent
//!   calls from C/C++/Python threads (e.g., cyclic `step()` + telemetry `read_*()`) never
//!   trigger Rust aliasing UB.

#![allow(unsafe_code)]

use std::ffi::CStr;
use std::os::raw::c_char;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Mutex;

use aim_ecat_master::{EcatMaster, EcatState, MockBackend};
use aim_ecat_protocol::config::TopologyConfig;
use aim_ecat_protocol::devices::dji::{DjiMotorCmd, DjiMotorGroupCmd};
use aim_ecat_protocol::devices::{TaskCommand, TaskFeedback};

/// Return status codes for all `aim_master_*` C functions.
pub const AIM_OK: i32 = 0;
pub const AIM_ERR_NULL_PTR: i32 = -1;
pub const AIM_ERR_INVALID_UTF8: i32 = -2;
pub const AIM_ERR_CONFIG: i32 = -3;
pub const AIM_ERR_MASTER: i32 = -4;
pub const AIM_ERR_NOT_FOUND: i32 = -5;
pub const AIM_ERR_UNSUPPORTED_OS: i32 = -6;
pub const AIM_ERR_PANIC: i32 = -7;

enum MasterVariant {
    Mock(EcatMaster<MockBackend>),
    #[cfg(target_os = "linux")]
    LinuxNic(EcatMaster<aim_ecat_master::RawNicBackend<aim_ecat_master::LinuxRawSocketLink>>),
}

/// Opaque thread-safe C handle owning an [`EcatMaster`] instance.
pub struct AimMasterHandle {
    inner: Mutex<MasterVariant>,
}

/// C-compatible 4-motor DJI feedback struct (`ReadDJIMotor`).
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct AimDjiMotorFeedback {
    pub online: [u8; 4],
    pub ecd: [u16; 4],
    pub rpm: [i16; 4],
    pub current: [i16; 4],
    pub temperature: [u8; 4],
    pub error_code: [u8; 4],
}

/// C-compatible HIPNUC IMU feedback struct.
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct AimImuFeedback {
    /// Quaternion `[w, x, y, z]`.
    pub quat: [f32; 4],
    /// Linear acceleration `[ax, ay, az]` (m/s^2).
    pub accel: [f32; 3],
    /// Angular velocity `[gx, gy, gz]` (rad/s).
    pub gyro: [f32; 3],
}

/// C-compatible bus health snapshot.
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct AimBusStatus {
    pub cycle_count: u64,
    pub state: u8,
    pub all_ready: u8,
    pub wkc: u16,
    pub expected_wkc: u16,
    pub slave_count: u16,
}

fn state_to_u8(s: EcatState) -> u8 {
    match s {
        EcatState::None => 0,
        EcatState::Init => 1,
        EcatState::PreOp => 2,
        EcatState::SafeOp => 4,
        EcatState::Op => 8,
        EcatState::Fault => 0x10,
    }
}

fn read_c_str(ptr: *const c_char) -> Result<String, i32> {
    if ptr.is_null() {
        return Err(AIM_ERR_NULL_PTR);
    }
    let s = unsafe { CStr::from_ptr(ptr) }
        .to_str()
        .map_err(|_| AIM_ERR_INVALID_UTF8)?;
    Ok(s.to_owned())
}

fn ffi_guard_i32(f: impl FnOnce() -> i32) -> i32 {
    catch_unwind(AssertUnwindSafe(f)).unwrap_or(AIM_ERR_PANIC)
}

fn ffi_guard_ptr<T>(f: impl FnOnce() -> *mut T) -> *mut T {
    catch_unwind(AssertUnwindSafe(f)).unwrap_or(std::ptr::null_mut())
}

fn lock_inner(handle: &AimMasterHandle) -> std::sync::MutexGuard<'_, MasterVariant> {
    handle
        .inner
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Create a new `EcatMaster` backed by `MockBackend` from a TaskEditor YAML path.
/// Returns NULL on error. Caller must free with [`aim_master_destroy`].
///
/// # Safety
/// `config_yaml_path` must be NULL or point to a valid NUL-terminated UTF-8 C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn aim_master_create_mock(
    config_yaml_path: *const c_char,
) -> *mut AimMasterHandle {
    ffi_guard_ptr(|| {
        let Ok(path) = read_c_str(config_yaml_path) else {
            return std::ptr::null_mut();
        };
        let Ok(topo) = TopologyConfig::from_file(path) else {
            return std::ptr::null_mut();
        };
        if topo.validate().is_err() {
            return std::ptr::null_mut();
        }
        let master = EcatMaster::new(topo, MockBackend::new());
        Box::into_raw(Box::new(AimMasterHandle {
            inner: Mutex::new(MasterVariant::Mock(master)),
        }))
    })
}

/// Create a new `EcatMaster` backed by Linux `AF_PACKET` raw EtherCAT NIC.
/// Returns NULL on non-Linux hosts or if NIC opening fails.
///
/// # Safety
/// `config_yaml_path` and `iface_override` must each be NULL or a valid NUL-terminated C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn aim_master_create_nic(
    config_yaml_path: *const c_char,
    iface_override: *const c_char,
) -> *mut AimMasterHandle {
    ffi_guard_ptr(|| {
        #[cfg(target_os = "linux")]
        {
            let Ok(path) = read_c_str(config_yaml_path) else {
                return std::ptr::null_mut();
            };
            let Ok(mut topo) = TopologyConfig::from_file(path) else {
                return std::ptr::null_mut();
            };
            if !iface_override.is_null()
                && let Ok(iface) = read_c_str(iface_override)
                && !iface.trim().is_empty()
            {
                topo.interface = iface;
            }
            if topo.validate().is_err() {
                return std::ptr::null_mut();
            }
            let Ok(nic) = aim_ecat_master::open_linux_raw_nic(&topo.interface) else {
                return std::ptr::null_mut();
            };
            let master = EcatMaster::new(topo, nic);
            Box::into_raw(Box::new(AimMasterHandle {
                inner: Mutex::new(MasterVariant::LinuxNic(master)),
            }))
        }
        #[cfg(not(target_os = "linux"))]
        {
            let _ = (config_yaml_path, iface_override);
            std::ptr::null_mut()
        }
    })
}

/// Scan bus, configure CoE SDOs, and transition slaves to OP.
///
/// # Safety
/// `handle` must be NULL or a live pointer returned by `aim_master_create_*`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn aim_master_start(handle: *mut AimMasterHandle) -> i32 {
    ffi_guard_i32(|| {
        let Some(h) = (unsafe { handle.as_ref() }) else {
            return AIM_ERR_NULL_PTR;
        };
        let mut inner = lock_inner(h);
        let res = match &mut *inner {
            MasterVariant::Mock(m) => m.start(),
            #[cfg(target_os = "linux")]
            MasterVariant::LinuxNic(m) => m.start(),
        };
        if res.is_ok() { AIM_OK } else { AIM_ERR_MASTER }
    })
}

/// Run cyclic steps until all slaves finish SDO argument handshake (`<= max_cycles`).
/// Returns positive handshake cycle count on success, or negative error code.
///
/// # Safety
/// `handle` must be NULL or a live pointer returned by `aim_master_create_*`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn aim_master_wait_ready(
    handle: *mut AimMasterHandle,
    max_cycles: u32,
) -> i32 {
    ffi_guard_i32(|| {
        let Some(h) = (unsafe { handle.as_ref() }) else {
            return AIM_ERR_NULL_PTR;
        };
        let mut inner = lock_inner(h);
        let res = match &mut *inner {
            MasterVariant::Mock(m) => m.wait_until_ready(max_cycles as usize),
            #[cfg(target_os = "linux")]
            MasterVariant::LinuxNic(m) => m.wait_until_ready(max_cycles as usize),
        };
        match res {
            Ok(cycles) => cycles as i32,
            Err(_) => AIM_ERR_MASTER,
        }
    })
}

/// Execute one deterministic EtherCAT cycle.
///
/// # Safety
/// `handle` must be NULL or a live pointer returned by `aim_master_create_*`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn aim_master_step(handle: *mut AimMasterHandle) -> i32 {
    ffi_guard_i32(|| {
        let Some(h) = (unsafe { handle.as_ref() }) else {
            return AIM_ERR_NULL_PTR;
        };
        let mut inner = lock_inner(h);
        let res = match &mut *inner {
            MasterVariant::Mock(m) => m.step(),
            #[cfg(target_os = "linux")]
            MasterVariant::LinuxNic(m) => m.step(),
        };
        if res.is_ok() { AIM_OK } else { AIM_ERR_MASTER }
    })
}

/// Explicitly kick the safety watchdog.
///
/// # Safety
/// `handle` must be NULL or a live pointer returned by `aim_master_create_*`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn aim_master_kick_watchdog(handle: *mut AimMasterHandle) -> i32 {
    ffi_guard_i32(|| {
        let Some(h) = (unsafe { handle.as_ref() }) else {
            return AIM_ERR_NULL_PTR;
        };
        let inner = lock_inner(h);
        match &*inner {
            MasterVariant::Mock(m) => m.kick_watchdog(),
            #[cfg(target_os = "linux")]
            MasterVariant::LinuxNic(m) => m.kick_watchdog(),
        }
        AIM_OK
    })
}

/// Write a 4-motor DJI group command (`enable[4]`, `cmd[4]`) to `(slave_pos, task_index)`.
///
/// # Safety
/// `handle` must be valid or NULL; `enable` and `cmd` must point to 4 readable elements or NULL.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn aim_master_write_dji(
    handle: *mut AimMasterHandle,
    slave_pos: usize,
    task_index: usize,
    enable: *const u8,
    cmd: *const i16,
) -> i32 {
    ffi_guard_i32(|| {
        let Some(h) = (unsafe { handle.as_ref() }) else {
            return AIM_ERR_NULL_PTR;
        };
        if enable.is_null() || cmd.is_null() {
            return AIM_ERR_NULL_PTR;
        }
        let en_slice = unsafe { std::slice::from_raw_parts(enable, 4) };
        let cmd_slice = unsafe { std::slice::from_raw_parts(cmd, 4) };
        let group = DjiMotorGroupCmd {
            motors: std::array::from_fn(|i| DjiMotorCmd {
                enable: en_slice[i],
                cmd: cmd_slice[i],
            }),
        };
        let task_cmd = TaskCommand::DjiMotor(group);
        let mut inner = lock_inner(h);
        let res = match &mut *inner {
            MasterVariant::Mock(m) => m.write_task_command(slave_pos, task_index, &task_cmd),
            #[cfg(target_os = "linux")]
            MasterVariant::LinuxNic(m) => m.write_task_command(slave_pos, task_index, &task_cmd),
        };
        if res.is_ok() { AIM_OK } else { AIM_ERR_MASTER }
    })
}

/// Read latest DJI 4-motor feedback from `(slave_pos, task_index)`.
///
/// # Safety
/// `handle` and `out` must each be NULL or valid properly aligned pointers.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn aim_master_read_dji(
    handle: *const AimMasterHandle,
    slave_pos: usize,
    task_index: usize,
    out: *mut AimDjiMotorFeedback,
) -> i32 {
    ffi_guard_i32(|| {
        let (Some(h), Some(out_ref)) = (unsafe { handle.as_ref() }, unsafe { out.as_mut() }) else {
            return AIM_ERR_NULL_PTR;
        };
        let inner = lock_inner(h);
        let extract = |snap: &aim_ecat_master::BusSnapshot| -> i32 {
            let Some(slave) = snap.slaves.get(slave_pos) else {
                return AIM_ERR_NOT_FOUND;
            };
            let Some(task) = slave.tasks.get(task_index) else {
                return AIM_ERR_NOT_FOUND;
            };
            let TaskFeedback::DjiMotor(g) = task.feedback else {
                return AIM_ERR_NOT_FOUND;
            };
            *out_ref = AimDjiMotorFeedback {
                online: std::array::from_fn(|i| g.motors[i].online),
                ecd: std::array::from_fn(|i| g.motors[i].ecd),
                rpm: std::array::from_fn(|i| g.motors[i].rpm),
                current: std::array::from_fn(|i| g.motors[i].current),
                temperature: std::array::from_fn(|i| g.motors[i].temperature),
                error_code: std::array::from_fn(|i| g.motors[i].error_code),
            };
            AIM_OK
        };
        match &*inner {
            MasterVariant::Mock(m) => m.read_snapshot_with(extract),
            #[cfg(target_os = "linux")]
            MasterVariant::LinuxNic(m) => m.read_snapshot_with(extract),
        }
    })
}

/// Read latest HIPNUC IMU feedback from `(slave_pos, task_index)`.
///
/// # Safety
/// `handle` and `out` must each be NULL or valid properly aligned pointers.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn aim_master_read_imu(
    handle: *const AimMasterHandle,
    slave_pos: usize,
    task_index: usize,
    out: *mut AimImuFeedback,
) -> i32 {
    ffi_guard_i32(|| {
        let (Some(h), Some(out_ref)) = (unsafe { handle.as_ref() }, unsafe { out.as_mut() }) else {
            return AIM_ERR_NULL_PTR;
        };
        let inner = lock_inner(h);
        let extract = |snap: &aim_ecat_master::BusSnapshot| -> i32 {
            let Some(slave) = snap.slaves.get(slave_pos) else {
                return AIM_ERR_NOT_FOUND;
            };
            let Some(task) = slave.tasks.get(task_index) else {
                return AIM_ERR_NOT_FOUND;
            };
            let TaskFeedback::HipnucImu(imu) = task.feedback else {
                return AIM_ERR_NOT_FOUND;
            };
            *out_ref = AimImuFeedback {
                quat: imu.quat,
                accel: imu.accel,
                gyro: imu.gyro,
            };
            AIM_OK
        };
        match &*inner {
            MasterVariant::Mock(m) => m.read_snapshot_with(extract),
            #[cfg(target_os = "linux")]
            MasterVariant::LinuxNic(m) => m.read_snapshot_with(extract),
        }
    })
}

/// Read current bus-wide status (`cycle_count`, `state`, `wkc`, `all_ready`).
///
/// # Safety
/// `handle` and `out` must each be NULL or valid properly aligned pointers.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn aim_master_bus_status(
    handle: *const AimMasterHandle,
    out: *mut AimBusStatus,
) -> i32 {
    ffi_guard_i32(|| {
        let (Some(h), Some(out_ref)) = (unsafe { handle.as_ref() }, unsafe { out.as_mut() }) else {
            return AIM_ERR_NULL_PTR;
        };
        let inner = lock_inner(h);
        let extract = |snap: &aim_ecat_master::BusSnapshot| {
            *out_ref = AimBusStatus {
                cycle_count: snap.cycle_count,
                state: snap.state.map_or(0, state_to_u8),
                all_ready: u8::from(snap.all_ready),
                wkc: snap.wkc,
                expected_wkc: snap.expected_wkc,
                slave_count: snap.slaves.len() as u16,
            };
        };
        match &*inner {
            MasterVariant::Mock(m) => m.read_snapshot_with(extract),
            #[cfg(target_os = "linux")]
            MasterVariant::LinuxNic(m) => m.read_snapshot_with(extract),
        }
        AIM_OK
    })
}

/// Immediately zero all slave actuator outputs while keeping OP active.
///
/// # Safety
/// `handle` must be NULL or a live pointer returned by `aim_master_create_*`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn aim_master_emergency_stop(handle: *mut AimMasterHandle) -> i32 {
    ffi_guard_i32(|| {
        let Some(h) = (unsafe { handle.as_ref() }) else {
            return AIM_ERR_NULL_PTR;
        };
        let mut inner = lock_inner(h);
        match &mut *inner {
            MasterVariant::Mock(m) => m.emergency_stop(),
            #[cfg(target_os = "linux")]
            MasterVariant::LinuxNic(m) => m.emergency_stop(),
        }
        AIM_OK
    })
}

/// Gracefully zero outputs and transition all slaves back to `INIT`.
///
/// # Safety
/// `handle` must be NULL or a live pointer returned by `aim_master_create_*`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn aim_master_shutdown(handle: *mut AimMasterHandle) -> i32 {
    ffi_guard_i32(|| {
        let Some(h) = (unsafe { handle.as_ref() }) else {
            return AIM_ERR_NULL_PTR;
        };
        let mut inner = lock_inner(h);
        let res = match &mut *inner {
            MasterVariant::Mock(m) => m.shutdown(),
            #[cfg(target_os = "linux")]
            MasterVariant::LinuxNic(m) => m.shutdown(),
        };
        if res.is_ok() { AIM_OK } else { AIM_ERR_MASTER }
    })
}

/// Destroy and free an `AimMasterHandle` (safe on NULL).
///
/// # Safety
/// `handle` must be NULL or a pointer previously returned by `aim_master_create_*` and not yet freed.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn aim_master_destroy(handle: *mut AimMasterHandle) {
    let _ = catch_unwind(AssertUnwindSafe(|| {
        if !handle.is_null() {
            let _ = unsafe { Box::from_raw(handle) };
        }
    }));
}

#[cfg(test)]
mod tests {
    use std::ffi::CString;

    use super::*;

    #[test]
    fn c_ffi_lifecycle_drives_dji_motor_and_reads_imu() {
        let cfg_path = CString::new(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../configs/topology/ax58100_bench.yaml"
        ))
        .unwrap();
        unsafe {
            let h = aim_master_create_mock(cfg_path.as_ptr());
            assert!(!h.is_null());
            assert_eq!(aim_master_start(h), AIM_OK);
            assert!(aim_master_wait_ready(h, 500) > 0);

            let en = [1u8, 0, 0, 0];
            let cmd = [1000i16, 0, 0, 0];
            for _ in 0..20 {
                assert_eq!(
                    aim_master_write_dji(h, 0, 0, en.as_ptr(), cmd.as_ptr()),
                    AIM_OK
                );
                assert_eq!(aim_master_step(h), AIM_OK);
            }

            let mut dji = AimDjiMotorFeedback::default();
            assert_eq!(aim_master_read_dji(h, 0, 0, &mut dji), AIM_OK);
            assert_eq!(dji.online[0], 1);
            assert!(dji.rpm[0] > 100);

            let mut imu = AimImuFeedback::default();
            assert_eq!(aim_master_read_imu(h, 0, 1, &mut imu), AIM_OK);
            assert!((imu.quat[0] - 1.0).abs() < 0.05);

            let mut st = AimBusStatus::default();
            assert_eq!(aim_master_bus_status(h, &mut st), AIM_OK);
            assert_eq!(st.all_ready, 1);

            assert_eq!(aim_master_emergency_stop(h), AIM_OK);
            assert_eq!(aim_master_shutdown(h), AIM_OK);
            aim_master_destroy(h);
        }
    }

    #[test]
    fn c_ffi_null_pointers_return_error_cleanly() {
        unsafe {
            assert_eq!(aim_master_start(std::ptr::null_mut()), AIM_ERR_NULL_PTR);
            assert_eq!(aim_master_step(std::ptr::null_mut()), AIM_ERR_NULL_PTR);
            assert_eq!(
                aim_master_emergency_stop(std::ptr::null_mut()),
                AIM_ERR_NULL_PTR
            );
            aim_master_destroy(std::ptr::null_mut());
        }
    }
}
