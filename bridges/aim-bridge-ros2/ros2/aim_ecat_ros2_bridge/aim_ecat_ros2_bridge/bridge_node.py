"""ROS 2 node bridging AIMEtherCAT-Rust `ecat-daemon` topics over 127.0.0.1."""

from __future__ import annotations

from typing import Any

import rclpy
from rclpy.node import Node
from rclpy.qos import HistoryPolicy, QoSProfile, ReliabilityPolicy
from std_srvs.srv import Trigger

from .client import DaemonClientError, EcatDaemonClient, resolve_auth_token
from .msg_convert import payload_to_ros2_msg, resolve_ros2_msg_class, ros2_msg_to_payload


class AimEcatRos2BridgeNode(Node):
    """Dynamic ROS 2 bridge node driven by `ecat-daemon`'s topology manifest."""

    def __init__(self) -> None:
        super().__init__("aim_ecat_ros2_bridge")

        self.declare_parameter("daemon_port", 18750)
        self.declare_parameter("token_env", "AIM_ECAT_TOKEN")
        self.declare_parameter("token_file", "")
        self.declare_parameter("telemetry_hz", 200)
        self.declare_parameter("heartbeat_hz", 0.0)
        self.declare_parameter("sensor_qos_best_effort", True)

        port = int(self.get_parameter("daemon_port").value)
        token_env = str(self.get_parameter("token_env").value)
        token_file = str(self.get_parameter("token_file").value)
        telemetry_hz = int(self.get_parameter("telemetry_hz").value)
        heartbeat_hz = float(self.get_parameter("heartbeat_hz").value)
        best_effort = bool(self.get_parameter("sensor_qos_best_effort").value)

        token = resolve_auth_token(token_env=token_env, token_file=token_file)
        self._client = EcatDaemonClient(port=port, token=token)
        manifest = self._client.connect()

        self._pub_qos = QoSProfile(
            reliability=(
                ReliabilityPolicy.BEST_EFFORT
                if best_effort
                else ReliabilityPolicy.RELIABLE
            ),
            history=HistoryPolicy.KEEP_LAST,
            depth=1,
        )
        self._sub_qos = QoSProfile(
            reliability=ReliabilityPolicy.RELIABLE,
            history=HistoryPolicy.KEEP_LAST,
            depth=1,
        )

        self._publishers: dict[str, tuple[Any, str]] = {}
        self._subscribers: list[Any] = []

        for pub_spec in manifest.get("publishers", []):
            topic = str(pub_spec["topic"])
            msg_type = str(pub_spec["msg_type"])
            msg_cls = resolve_ros2_msg_class(msg_type)
            pub = self.create_publisher(msg_cls, topic, self._pub_qos)
            self._publishers[topic] = (pub, msg_type)
            self.get_logger().info(f"Pub  {topic} [{msg_type}]")

        for sub_spec in manifest.get("subscribers", []):
            topic = str(sub_spec["topic"])
            msg_type = str(sub_spec["msg_type"])
            msg_cls = resolve_ros2_msg_class(msg_type)
            sub = self.create_subscription(
                msg_cls,
                topic,
                self._make_cmd_callback(topic, msg_type),
                self._sub_qos,
            )
            self._subscribers.append(sub)
            self.get_logger().info(f"Sub  {topic} [{msg_type}]")

        self._estop_srv = self.create_service(
            Trigger, "/ecat/emergency_stop", self._handle_estop
        )

        if heartbeat_hz > 0.0:
            self._hb_timer = self.create_timer(1.0 / heartbeat_hz, self._send_heartbeat)
        else:
            self._hb_timer = None

        self._client.start_reader(
            on_telemetry=self._on_telemetry,
            on_event=self._on_event,
            on_disconnect=self._on_disconnect,
        )
        self._client.subscribe(telemetry_hz)

        self.get_logger().info(
            f"Connected to ecat-daemon on 127.0.0.1:{port} "
            f"(telemetry_hz={telemetry_hz}, pubs={len(self._publishers)}, subs={len(self._subscribers)})"
        )

    def _make_cmd_callback(self, topic: str, msg_type: str):
        def _cb(msg: Any) -> None:
            try:
                data = ros2_msg_to_payload(msg_type, msg)
                self._client.publish_command(topic, msg_type, data)
            except Exception as exc:  # noqa: BLE001
                self.get_logger().error(f"Failed to forward command on {topic}: {exc}")

        return _cb

    def _on_telemetry(self, frame: dict[str, Any]) -> None:
        stamp = self.get_clock().now().to_msg()
        for item in frame.get("topics", []):
            topic = item.get("topic")
            entry = self._publishers.get(topic)
            if entry is None:
                continue
            pub, expected_type = entry
            payload = item.get("payload", {})
            msg_type = payload.get("msg_type", expected_type)
            data = payload.get("data", {})
            try:
                ros_msg = payload_to_ros2_msg(msg_type, data, stamp=stamp)
                pub.publish(ros_msg)
            except Exception as exc:  # noqa: BLE001
                self.get_logger().error(f"Failed to publish {topic}: {exc}")

    def _on_event(self, event: dict[str, Any]) -> None:
        ev_type = event.get("type")
        if ev_type == "command_ack" and not event.get("ok", True):
            self.get_logger().warn(
                f"Command rejected on {event.get('topic')}: {event.get('error')}"
            )
        elif ev_type == "error":
            self.get_logger().error(f"ecat-daemon error: {event.get('message')}")

    def _on_disconnect(self, err: Exception | None) -> None:
        self.get_logger().error(f"Disconnected from ecat-daemon: {err}")

    def _send_heartbeat(self) -> None:
        try:
            self._client.heartbeat()
        except Exception as exc:  # noqa: BLE001
            self.get_logger().warn(f"Heartbeat send failed: {exc}")

    def _handle_estop(
        self, _request: Trigger.Request, response: Trigger.Response
    ) -> Trigger.Response:
        try:
            self._client.emergency_stop()
            response.success = True
            response.message = "EmergencyStop forwarded to ecat-daemon"
        except Exception as exc:  # noqa: BLE001
            response.success = False
            response.message = str(exc)
        return response

    def destroy_node(self) -> bool:
        try:
            self._client.emergency_stop()
        except Exception:  # noqa: BLE001
            pass
        self._client.close()
        return super().destroy_node()


def main(args: list[str] | None = None) -> None:
    rclpy.init(args=args)
    node = None
    try:
        node = AimEcatRos2BridgeNode()
        rclpy.spin(node)
    except (KeyboardInterrupt, DaemonClientError) as exc:
        if isinstance(exc, DaemonClientError):
            print(f"[aim_ecat_ros2_bridge] {exc}")
    finally:
        if node is not None:
            node.destroy_node()
        if rclpy.ok():
            rclpy.shutdown()


if __name__ == "__main__":
    main()
