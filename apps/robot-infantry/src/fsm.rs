//! Safety-first finite state machine for a RoboMaster Infantry robot.

use aim_ctrl_core::RcControlInput;
use aim_ecat_protocol::devices::rc::RcSwitch;

/// Top-level robot operating mode.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum RobotMode {
    /// All actuators force-disabled and zeroed (default on boot or RC down).
    #[default]
    SafeOff,
    /// Bus healthy and RC online, waiting for operator enable.
    Idle,
    /// Chassis follows gimbal heading under manual RC velocity commands.
    ManualChassisFollow,
    /// Continuous omnidirectional spin-top ("小陀螺") with field-oriented translation.
    SpinTop,
    /// Bus WKC failure or safety trip; requires returning right switch to Down to clear.
    Fault,
}

/// Deterministic robot mode FSM driven by bus health and DJI RC switches.
#[derive(Debug, Default)]
pub struct InfantryFsm {
    mode: RobotMode,
}

impl InfantryFsm {
    pub const fn new() -> Self {
        Self {
            mode: RobotMode::SafeOff,
        }
    }

    pub const fn mode(&self) -> RobotMode {
        self.mode
    }

    pub fn is_actuators_enabled(&self) -> bool {
        matches!(
            self.mode,
            RobotMode::ManualChassisFollow | RobotMode::SpinTop
        )
    }

    /// Update state machine from EtherCAT bus readiness and normalized RC input.
    pub fn update(&mut self, bus_ready: bool, rc: &RcControlInput) -> RobotMode {
        if !bus_ready {
            self.mode = RobotMode::Fault;
            return self.mode;
        }
        if !rc.online {
            self.mode = RobotMode::SafeOff;
            return self.mode;
        }

        // Right switch: Down = SafeOff/Idle, Mid = ManualChassisFollow, Up = SpinTop
        match rc.right_switch {
            RcSwitch::Down | RcSwitch::Unknown => {
                self.mode = if rc.left_switch == RcSwitch::Mid {
                    RobotMode::Idle
                } else {
                    RobotMode::SafeOff
                };
            }
            RcSwitch::Mid => {
                if self.mode != RobotMode::Fault {
                    self.mode = RobotMode::ManualChassisFollow;
                }
            }
            RcSwitch::Up => {
                if self.mode != RobotMode::Fault {
                    self.mode = RobotMode::SpinTop;
                }
            }
        }
        self.mode()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fsm_enforces_safe_off_and_fault_latch() {
        let mut fsm = InfantryFsm::new();
        let mut rc = RcControlInput {
            online: true,
            right_switch: RcSwitch::Mid,
            ..Default::default()
        };
        assert_eq!(fsm.update(true, &rc), RobotMode::ManualChassisFollow);
        assert!(fsm.is_actuators_enabled());

        // Bus drops -> Fault latches
        assert_eq!(fsm.update(false, &rc), RobotMode::Fault);
        assert!(!fsm.is_actuators_enabled());
        // Still fault even after bus recovers until switch returns Down
        assert_eq!(fsm.update(true, &rc), RobotMode::Fault);

        rc.right_switch = RcSwitch::Down;
        assert_eq!(fsm.update(true, &rc), RobotMode::SafeOff);
        rc.right_switch = RcSwitch::Up;
        assert_eq!(fsm.update(true, &rc), RobotMode::SpinTop);
    }
}
