"""Launch file for AIMEtherCAT-Rust ROS 2 bridge node."""

from launch import LaunchDescription
from launch.actions import DeclareLaunchArgument
from launch.substitutions import LaunchConfiguration
from launch_ros.actions import Node


def generate_launch_description() -> LaunchDescription:
    return LaunchDescription(
        [
            DeclareLaunchArgument("daemon_port", default_value="18750"),
            DeclareLaunchArgument("token_env", default_value="AIM_ECAT_TOKEN"),
            DeclareLaunchArgument("token_file", default_value=""),
            DeclareLaunchArgument("telemetry_hz", default_value="200"),
            DeclareLaunchArgument("heartbeat_hz", default_value="0.0"),
            DeclareLaunchArgument("sensor_qos_best_effort", default_value="true"),
            Node(
                package="aim_ecat_ros2_bridge",
                executable="ecat_bridge_node",
                name="aim_ecat_ros2_bridge",
                output="screen",
                parameters=[
                    {
                        "daemon_port": LaunchConfiguration("daemon_port"),
                        "token_env": LaunchConfiguration("token_env"),
                        "token_file": LaunchConfiguration("token_file"),
                        "telemetry_hz": LaunchConfiguration("telemetry_hz"),
                        "heartbeat_hz": LaunchConfiguration("heartbeat_hz"),
                        "sensor_qos_best_effort": LaunchConfiguration(
                            "sensor_qos_best_effort"
                        ),
                    }
                ],
            ),
        ]
    )
