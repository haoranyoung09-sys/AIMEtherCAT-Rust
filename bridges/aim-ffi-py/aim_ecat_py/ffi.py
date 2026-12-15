"""Zero-dependency Python `ctypes` wrapper around `aim-ffi-c`."""

from __future__ import annotations

import ctypes
from dataclasses import dataclass
import os
from pathlib import Path
import sys
from typing import Optional, Sequence


class _AimDjiMotorFeedback(ctypes.Structure):
    _fields_ = [
        ("online", ctypes.c_uint8 * 4),
        ("ecd", ctypes.c_uint16 * 4),
        ("rpm", ctypes.c_int16 * 4),
        ("current", ctypes.c_int16 * 4),
        ("temperature", ctypes.c_uint8 * 4),
        ("error_code", ctypes.c_uint8 * 4),
    ]


class _AimImuFeedback(ctypes.Structure):
    _fields_ = [
        ("quat", ctypes.c_float * 4),
        ("accel", ctypes.c_float * 3),
        ("gyro", ctypes.c_float * 3),
    ]


class _AimBusStatus(ctypes.Structure):
    _fields_ = [
        ("cycle_count", ctypes.c_uint64),
        ("state", ctypes.c_uint8),
        ("all_ready", ctypes.c_uint8),
        ("wkc", ctypes.c_uint16),
        ("expected_wkc", ctypes.c_uint16),
        ("slave_count", ctypes.c_uint16),
    ]


@dataclass(frozen=True)
class DjiMotorFeedback:
    online: tuple[int, int, int, int]
    ecd: tuple[int, int, int, int]
    rpm: tuple[int, int, int, int]
    current: tuple[int, int, int, int]
    temperature: tuple[int, int, int, int]
    error_code: tuple[int, int, int, int]


@dataclass(frozen=True)
class ImuFeedback:
    quat: tuple[float, float, float, float]
    accel: tuple[float, float, float]
    gyro: tuple[float, float, float]


@dataclass(frozen=True)
class BusStatus:
    cycle_count: int
    state: int
    all_ready: bool
    wkc: int
    expected_wkc: int
    slave_count: int


def _default_lib_name() -> str:
    if sys.platform.startswith("win"):
        return "aim_ffi_c.dll"
    if sys.platform == "darwin":
        return "libaim_ffi_c.dylib"
    return "libaim_ffi_c.so"


def load_ffi_library(lib_path: Optional[str | os.PathLike[str]] = None) -> ctypes.CDLL:
    """Locate and load the compiled `aim_ffi_c` shared library."""
    candidates: list[Path] = []
    if lib_path:
        candidates.append(Path(lib_path))
    env_lib = os.environ.get("AIM_ECAT_FFI_LIB", "").strip()
    if env_lib:
        candidates.append(Path(env_lib))

    lib_name = _default_lib_name()
    repo_root = Path(__file__).resolve().parents[3]
    candidates.extend(
        [
            repo_root / "target" / "release" / lib_name,
            repo_root / "target" / "debug" / lib_name,
        ]
    )

    for path in candidates:
        if path.is_file():
            lib = ctypes.CDLL(str(path))
            _configure_signatures(lib)
            return lib

    raise FileNotFoundError(
        f"Could not find '{lib_name}'. Build it with `cargo build --release -p aim-ffi-c` "
        f"or set AIM_ECAT_FFI_LIB."
    )


def _configure_signatures(lib: ctypes.CDLL) -> None:
    c_void_p = ctypes.c_void_p
    c_char_p = ctypes.c_char_p
    c_int32 = ctypes.c_int32
    c_uint32 = ctypes.c_uint32
    c_size_t = ctypes.c_size_t

    lib.aim_master_create_mock.argtypes = [c_char_p]
    lib.aim_master_create_mock.restype = c_void_p
    lib.aim_master_create_nic.argtypes = [c_char_p, c_char_p]
    lib.aim_master_create_nic.restype = c_void_p
    lib.aim_master_start.argtypes = [c_void_p]
    lib.aim_master_start.restype = c_int32
    lib.aim_master_wait_ready.argtypes = [c_void_p, c_uint32]
    lib.aim_master_wait_ready.restype = c_int32
    lib.aim_master_step.argtypes = [c_void_p]
    lib.aim_master_step.restype = c_int32
    lib.aim_master_kick_watchdog.argtypes = [c_void_p]
    lib.aim_master_kick_watchdog.restype = c_int32
    lib.aim_master_write_dji.argtypes = [
        c_void_p,
        c_size_t,
        c_size_t,
        ctypes.POINTER(ctypes.c_uint8),
        ctypes.POINTER(ctypes.c_int16),
    ]
    lib.aim_master_write_dji.restype = c_int32
    lib.aim_master_read_dji.argtypes = [
        c_void_p,
        c_size_t,
        c_size_t,
        ctypes.POINTER(_AimDjiMotorFeedback),
    ]
    lib.aim_master_read_dji.restype = c_int32
    lib.aim_master_read_imu.argtypes = [
        c_void_p,
        c_size_t,
        c_size_t,
        ctypes.POINTER(_AimImuFeedback),
    ]
    lib.aim_master_read_imu.restype = c_int32
    lib.aim_master_bus_status.argtypes = [c_void_p, ctypes.POINTER(_AimBusStatus)]
    lib.aim_master_bus_status.restype = c_int32
    lib.aim_master_emergency_stop.argtypes = [c_void_p]
    lib.aim_master_emergency_stop.restype = c_int32
    lib.aim_master_shutdown.argtypes = [c_void_p]
    lib.aim_master_shutdown.restype = c_int32
    lib.aim_master_destroy.argtypes = [c_void_p]
    lib.aim_master_destroy.restype = None


class AimEcatMaster:
    """High-level context-managed Python wrapper for AIMEtherCAT-Rust master."""

    def __init__(
        self,
        config_path: str | os.PathLike[str],
        *,
        mock: bool = True,
        interface: Optional[str] = None,
        lib_path: Optional[str | os.PathLike[str]] = None,
    ) -> None:
        self._lib = load_ffi_library(lib_path)
        cfg_bytes = str(Path(config_path)).encode("utf-8")
        if mock:
            handle = self._lib.aim_master_create_mock(cfg_bytes)
        else:
            iface_bytes = interface.encode("utf-8") if interface else None
            handle = self._lib.aim_master_create_nic(cfg_bytes, iface_bytes)
        if not handle:
            raise RuntimeError(
                f"Failed to create AimEcatMaster from '{config_path}' (mock={mock})"
            )
        self._handle: Optional[int] = int(handle)

    def __enter__(self) -> "AimEcatMaster":
        return self

    def __exit__(self, _exc_type, _exc, _tb) -> None:
        self.close()

    def start(self) -> None:
        self._check(self._lib.aim_master_start(self._require_handle()), "start")

    def wait_ready(self, max_cycles: int = 500) -> int:
        rc = self._lib.aim_master_wait_ready(self._require_handle(), int(max_cycles))
        if rc < 0:
            raise RuntimeError(f"aim_master_wait_ready failed with code {rc}")
        return int(rc)

    def step(self) -> None:
        self._check(self._lib.aim_master_step(self._require_handle()), "step")

    def kick_watchdog(self) -> None:
        self._check(
            self._lib.aim_master_kick_watchdog(self._require_handle()), "kick_watchdog"
        )

    def write_dji(
        self,
        slave_pos: int,
        task_index: int,
        enable: Sequence[int],
        cmd: Sequence[int],
    ) -> None:
        if len(enable) != 4 or len(cmd) != 4:
            raise ValueError("enable and cmd must each have length 4")
        en_arr = (ctypes.c_uint8 * 4)(*(int(v) for v in enable))
        cmd_arr = (ctypes.c_int16 * 4)(*(int(v) for v in cmd))
        self._check(
            self._lib.aim_master_write_dji(
                self._require_handle(), slave_pos, task_index, en_arr, cmd_arr
            ),
            "write_dji",
        )

    def read_dji(self, slave_pos: int, task_index: int) -> DjiMotorFeedback:
        out = _AimDjiMotorFeedback()
        self._check(
            self._lib.aim_master_read_dji(
                self._require_handle(), slave_pos, task_index, ctypes.byref(out)
            ),
            "read_dji",
        )
        return DjiMotorFeedback(
            online=tuple(out.online),
            ecd=tuple(out.ecd),
            rpm=tuple(out.rpm),
            current=tuple(out.current),
            temperature=tuple(out.temperature),
            error_code=tuple(out.error_code),
        )

    def read_imu(self, slave_pos: int, task_index: int) -> ImuFeedback:
        out = _AimImuFeedback()
        self._check(
            self._lib.aim_master_read_imu(
                self._require_handle(), slave_pos, task_index, ctypes.byref(out)
            ),
            "read_imu",
        )
        return ImuFeedback(
            quat=tuple(out.quat),
            accel=tuple(out.accel),
            gyro=tuple(out.gyro),
        )

    def bus_status(self) -> BusStatus:
        out = _AimBusStatus()
        self._check(
            self._lib.aim_master_bus_status(self._require_handle(), ctypes.byref(out)),
            "bus_status",
        )
        return BusStatus(
            cycle_count=int(out.cycle_count),
            state=int(out.state),
            all_ready=bool(out.all_ready),
            wkc=int(out.wkc),
            expected_wkc=int(out.expected_wkc),
            slave_count=int(out.slave_count),
        )

    def emergency_stop(self) -> None:
        self._check(
            self._lib.aim_master_emergency_stop(self._require_handle()),
            "emergency_stop",
        )

    def close(self) -> None:
        if self._handle is not None:
            try:
                self._lib.aim_master_shutdown(self._handle)
            finally:
                self._lib.aim_master_destroy(self._handle)
                self._handle = None

    def _require_handle(self) -> int:
        if self._handle is None:
            raise RuntimeError("AimEcatMaster handle is closed")
        return self._handle

    @staticmethod
    def _check(rc: int, op: str) -> None:
        if rc != 0:
            raise RuntimeError(f"aim_master_{op} failed with code {rc}")
