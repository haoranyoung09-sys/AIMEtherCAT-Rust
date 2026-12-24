#ifndef AIM_ECAT_FFI_H
#define AIM_ECAT_FFI_H

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

#define AIM_OK 0
#define AIM_ERR_NULL_PTR -1
#define AIM_ERR_INVALID_UTF8 -2
#define AIM_ERR_CONFIG -3
#define AIM_ERR_MASTER -4
#define AIM_ERR_NOT_FOUND -5
#define AIM_ERR_UNSUPPORTED_OS -6
#define AIM_ERR_PANIC -7

typedef struct AimMasterHandle AimMasterHandle;

typedef struct AimDjiMotorFeedback {
    uint8_t online[4];
    uint16_t ecd[4];
    int16_t rpm[4];
    int16_t current[4];
    uint8_t temperature[4];
    uint8_t error_code[4];
} AimDjiMotorFeedback;

typedef struct AimImuFeedback {
    float quat[4];
    float accel[3];
    float gyro[3];
} AimImuFeedback;

typedef struct AimBusStatus {
    uint64_t cycle_count;
    uint8_t state;
    uint8_t all_ready;
    uint16_t wkc;
    uint16_t expected_wkc;
    uint16_t slave_count;
} AimBusStatus;

AimMasterHandle *aim_master_create_mock(const char *config_yaml_path);
AimMasterHandle *aim_master_create_nic(const char *config_yaml_path, const char *iface_override);

int32_t aim_master_start(AimMasterHandle *handle);
int32_t aim_master_wait_ready(AimMasterHandle *handle, uint32_t max_cycles);
int32_t aim_master_step(AimMasterHandle *handle);
int32_t aim_master_kick_watchdog(AimMasterHandle *handle);

int32_t aim_master_write_dji(
    AimMasterHandle *handle,
    size_t slave_pos,
    size_t task_index,
    const uint8_t enable[4],
    const int16_t cmd[4]
);

int32_t aim_master_read_dji(
    const AimMasterHandle *handle,
    size_t slave_pos,
    size_t task_index,
    AimDjiMotorFeedback *out
);

int32_t aim_master_read_imu(
    const AimMasterHandle *handle,
    size_t slave_pos,
    size_t task_index,
    AimImuFeedback *out
);

int32_t aim_master_bus_status(const AimMasterHandle *handle, AimBusStatus *out);
int32_t aim_master_emergency_stop(AimMasterHandle *handle);
int32_t aim_master_shutdown(AimMasterHandle *handle);
void aim_master_destroy(AimMasterHandle *handle);

#ifdef __cplusplus
}
#endif

#endif /* AIM_ECAT_FFI_H */
