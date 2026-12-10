//! IMU sensor frame codec.

/// IMU attitude and inertial measurement sample.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct ImuFrame {
    /// Quaternion `[w, x, y, z]`.
    pub quat: [f32; 4],
    /// Angular velocity `[gx, gy, gz]` in rad/s.
    pub gyro: [f32; 3],
    /// Linear acceleration `[ax, ay, az]` in m/s^2.
    pub accel: [f32; 3],
}
