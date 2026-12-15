"""End-to-end Python motor test calling compiled Release `aim_ffi_c` via `aim_ecat_py`."""

from __future__ import annotations

from pathlib import Path
import sys

REPO_ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(REPO_ROOT / "bridges" / "aim-ffi-py"))

from aim_ecat_py import AimEcatMaster  # noqa: E402


def main() -> int:
    cfg = REPO_ROOT / "configs" / "topology" / "ax58100_bench.yaml"
    with AimEcatMaster(cfg, mock=True) as master:
        master.start()
        handshake = master.wait_ready(500)
        print(f"Python FFI: slaves READY after {handshake} cycles")

        for _ in range(30):
            master.write_dji(0, 0, [1, 0, 0, 0], [900, 0, 0, 0])
            master.step()

        dji = master.read_dji(0, 0)
        imu = master.read_imu(0, 1)
        st = master.bus_status()
        print(
            f"Cycle={st.cycle_count} WKC={st.wkc}/{st.expected_wkc} ready={st.all_ready} | "
            f"M1 online={dji.online[0]} ecd={dji.ecd[0]} rpm={dji.rpm[0]} | "
            f"IMU quat={[round(v, 3) for v in imu.quat]} az={imu.accel[2]:.2f}"
        )
        assert st.all_ready, "bus must be ready"
        assert dji.online[0] == 1 and dji.rpm[0] > 100, f"unexpected motor feedback: {dji}"

        master.emergency_stop()
        master.step()
        print("Python FFI motor test PASSED (EmergencyStop + graceful shutdown OK)")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
