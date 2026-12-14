"""Bidirectional converters between ecat-daemon JSON payloads and ROS 2 messages."""

from __future__ import annotations

from typing import Any


def resolve_ros2_msg_class(msg_type: str) -> Any:
    """Import and return the ROS 2 message class for a canonical `pkg/msg/Name` string."""
    parts = msg_type.split("/")
    if len(parts) != 3 or parts[1] != "msg":
        raise ValueError(f"Invalid ROS 2 message type '{msg_type}'")
    pkg_name, _, cls_name = parts
    mod = __import__(f"{pkg_name}.msg", fromlist=[cls_name])
    return getattr(mod, cls_name)


def payload_to_ros2_msg(msg_type: str, data: dict[str, Any], stamp: Any = None) -> Any:
    """Convert an `ecat-daemon` JSON read payload into a populated ROS 2 message instance."""
    cls = resolve_ros2_msg_class(msg_type)
    msg = cls()

    if msg_type == "std_msgs/msg/Float32":
        msg.data = float(data["data"])
        return msg

    if msg_type == "sensor_msgs/msg/Imu":
        if stamp is not None:
            msg.header.stamp = stamp
        msg.header.frame_id = str(data.get("frame_id", "imu_link"))
        q = data["orientation_wxyz"]
        msg.orientation.w = float(q[0])
        msg.orientation.x = float(q[1])
        msg.orientation.y = float(q[2])
        msg.orientation.z = float(q[3])
        a = data["linear_acceleration"]
        msg.linear_acceleration.x = float(a[0])
        msg.linear_acceleration.y = float(a[1])
        msg.linear_acceleration.z = float(a[2])
        g = data["angular_velocity"]
        msg.angular_velocity.x = float(g[0])
        msg.angular_velocity.y = float(g[1])
        msg.angular_velocity.z = float(g[2])
        return msg

    # All custom_msgs/msg/Read* fields match the JSON keys 1:1
    for key, val in data.items():
        if hasattr(msg, key):
            setattr(msg, key, val)
    return msg


def ros2_msg_to_payload(msg_type: str, msg: Any) -> dict[str, Any]:
    """Convert a ROS 2 `custom_msgs/msg/Write*` message into a JSON dict for `ecat-daemon`."""
    if msg_type == "custom_msgs/msg/WriteDJIMotor":
        return {
            "enable": [int(v) for v in msg.enable],
            "cmd": [int(v) for v in msg.cmd],
        }
    if msg_type == "custom_msgs/msg/WriteDmMotorMit":
        return {
            "enable": int(msg.enable),
            "position": float(msg.position),
            "velocity": float(msg.velocity),
            "kp": float(msg.kp),
            "kd": float(msg.kd),
            "torque": float(msg.torque),
        }
    if msg_type == "custom_msgs/msg/WriteDmMotorPosSpeed":
        return {
            "enable": int(msg.enable),
            "position": float(msg.position),
            "speed": float(msg.speed),
        }
    if msg_type == "custom_msgs/msg/WriteDmMotorSpeed":
        return {
            "enable": int(msg.enable),
            "speed": float(msg.speed),
        }
    if msg_type == "custom_msgs/msg/WriteDDMotor":
        return {
            "enable": [int(v) for v in msg.enable],
            "cmd": [int(v) for v in msg.cmd],
        }
    if msg_type == "custom_msgs/msg/WriteLkMotorCurrent":
        return {
            "enable": int(msg.enable),
            "torque": int(msg.torque),
        }
    if msg_type == "custom_msgs/msg/WriteLkMotorSpeed":
        return {
            "enable": int(msg.enable),
            "torque_limit": int(msg.torque_limit),
            "speed": int(msg.speed),
        }
    if msg_type == "custom_msgs/msg/WriteLkMotorPos":
        return {
            "enable": int(msg.enable),
            "angle": int(msg.angle),
        }
    if msg_type == "custom_msgs/msg/WriteLkMotorPosSpeed":
        return {
            "enable": int(msg.enable),
            "speed_limit": int(msg.speed_limit),
            "angle": int(msg.angle),
        }
    if msg_type == "custom_msgs/msg/WriteLkMotorSinglePos":
        return {
            "enable": int(msg.enable),
            "direction": int(msg.direction),
            "angle": int(msg.angle),
        }
    if msg_type == "custom_msgs/msg/WriteLkMotorSinglePosSpeed":
        return {
            "enable": int(msg.enable),
            "direction": int(msg.direction),
            "speed_limit": int(msg.speed_limit),
            "angle": int(msg.angle),
        }
    if msg_type == "custom_msgs/msg/WriteLkMotorMultiCurrent":
        return {
            "currents": [int(v) for v in msg.currents],
        }
    if msg_type == "custom_msgs/msg/WriteSuperCap":
        return {
            "cap_enable": int(msg.cap_enable),
            "do_charge": int(msg.do_charge),
            "max_charge_power": int(msg.max_charge_power),
            "allow_charge_power": int(msg.allow_charge_power),
        }
    if msg_type in (
        "custom_msgs/msg/WriteDSHOT",
        "custom_msgs/msg/WriteOnBoardPWM",
        "custom_msgs/msg/WriteExternalPWM",
    ):
        return {
            "channels": [int(v) for v in msg.channels],
        }
    raise ValueError(f"Unsupported ROS 2 write message type '{msg_type}'")
