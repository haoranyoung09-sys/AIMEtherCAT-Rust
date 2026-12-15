#include <cstdio>
#include <cstdlib>

#include "aim_ecat.h"

int main(int argc, char **argv) {
  const char *cfg_path =
      (argc > 1) ? argv[1] : "../../configs/topology/ax58100_bench.yaml";

  AimMasterHandle *master = aim_master_create_mock(cfg_path);
  if (!master) {
    std::fprintf(stderr, "Failed to create AimMasterHandle from %s\n", cfg_path);
    return 1;
  }

  if (aim_master_start(master) != AIM_OK) {
    std::fprintf(stderr, "aim_master_start failed\n");
    aim_master_destroy(master);
    return 1;
  }

  const int32_t handshake = aim_master_wait_ready(master, 500);
  if (handshake < 0) {
    std::fprintf(stderr, "aim_master_wait_ready failed (%d)\n", handshake);
    aim_master_shutdown(master);
    aim_master_destroy(master);
    return 1;
  }
  std::printf("Slaves READY after %d handshake cycles\n", handshake);

  const uint8_t enable[4] = {1, 0, 0, 0};
  const int16_t cmd[4] = {800, 0, 0, 0};
  for (int i = 0; i < 30; ++i) {
    aim_master_write_dji(master, 0, 0, enable, cmd);
    aim_master_step(master);
  }

  AimDjiMotorFeedback dji{};
  AimImuFeedback imu{};
  AimBusStatus status{};
  aim_master_read_dji(master, 0, 0, &dji);
  aim_master_read_imu(master, 0, 1, &imu);
  aim_master_bus_status(master, &status);

  std::printf("Cycle=%llu WKC=%u/%u | M1 online=%u ecd=%u rpm=%d | IMU az=%.2f\n",
              static_cast<unsigned long long>(status.cycle_count),
              status.wkc, status.expected_wkc,
              dji.online[0], dji.ecd[0], dji.rpm[0], imu.accel[2]);

  aim_master_emergency_stop(master);
  aim_master_shutdown(master);
  aim_master_destroy(master);
  return 0;
}
