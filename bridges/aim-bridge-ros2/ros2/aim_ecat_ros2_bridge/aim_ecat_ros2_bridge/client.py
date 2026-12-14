"""Authenticated 127.0.0.1 NDJSON client for AIMEtherCAT-Rust ecat-daemon.

Uses only the Python standard library so it works inside ROS 2 (`rclpy`) as well
as standalone on Windows/Linux for bench diagnostics and smoke testing.
"""

from __future__ import annotations

import argparse
import json
import os
from pathlib import Path
import socket
import threading
import time
from typing import Any, Callable, Optional


class DaemonClientError(RuntimeError):
    """Raised when connection, authentication, or wire framing fails."""


def resolve_auth_token(token_env: str = "AIM_ECAT_TOKEN", token_file: str = "") -> str:
    """Resolve the mandatory daemon auth token from a file or environment variable."""
    if token_file:
        text = Path(token_file).read_text(encoding="utf-8").strip()
        if text:
            return text
    env_val = os.environ.get(token_env, "").strip()
    if env_val:
        return env_val
    raise DaemonClientError(
        f"Missing auth token: set environment variable '{token_env}' or provide token_file"
    )


class EcatDaemonClient:
    """Thread-safe authenticated client for `ecat-daemon` strictly over `127.0.0.1`."""

    def __init__(
        self,
        port: int = 18750,
        token: str = "",
        host: str = "127.0.0.1",
        timeout_sec: float = 5.0,
    ) -> None:
        if host != "127.0.0.1":
            raise DaemonClientError(
                f"Refusing non-loopback host '{host}': ecat-daemon only listens on 127.0.0.1"
            )
        if len(token.strip()) < 16:
            raise DaemonClientError("Authentication token must be at least 16 characters")
        self._host = host
        self._port = int(port)
        self._token = token.strip()
        self._timeout = timeout_sec
        self._sock: Optional[socket.socket] = None
        self._reader = None
        self._write_lock = threading.Lock()
        self._stop_event = threading.Event()
        self._rx_thread: Optional[threading.Thread] = None
        self.protocol_version: int = 0
        self.manifest: dict[str, Any] = {}

    def connect(self) -> dict[str, Any]:
        """Connect to `127.0.0.1:<port>`, perform mandatory auth, and return the topic manifest."""
        sock = socket.create_connection((self._host, self._port), timeout=self._timeout)
        sock.setsockopt(socket.IPPROTO_TCP, socket.TCP_NODELAY, 1)
        sock.settimeout(self._timeout)
        self._sock = sock
        self._reader = sock.makefile("r", encoding="utf-8", newline="\n")

        self._send_raw({"type": "auth", "token": self._token})
        resp = self._recv_one()
        if resp is None:
            self.close()
            raise DaemonClientError("ecat-daemon closed connection during auth handshake")
        if resp.get("type") != "auth_ok":
            self.close()
            raise DaemonClientError(f"Authentication failed: {resp}")

        self.protocol_version = int(resp.get("protocol_version", 0))
        self.manifest = dict(resp.get("manifest", {}))
        sock.settimeout(0.5)
        return self.manifest

    def subscribe(self, telemetry_hz: int = 200) -> None:
        """Start or update periodic telemetry streaming from `ecat-daemon`."""
        hz = max(0, min(1000, int(telemetry_hz)))
        self._send_raw({"type": "subscribe", "telemetry_hz": hz})

    def publish_command(self, topic: str, msg_type: str, data: dict[str, Any]) -> None:
        """Send a typed ROS 2 actuator command to `ecat-daemon`."""
        self._send_raw(
            {
                "type": "publish_command",
                "topic": topic,
                "payload": {
                    "msg_type": msg_type,
                    "data": data,
                },
            }
        )

    def heartbeat(self) -> None:
        """Send an explicit watchdog heartbeat to `ecat-daemon`."""
        self._send_raw({"type": "heartbeat"})

    def emergency_stop(self) -> None:
        """Immediately drive all slave actuators to safe init/zero outputs."""
        self._send_raw({"type": "emergency_stop"})

    def ping(self) -> None:
        """Send a liveness ping."""
        self._send_raw({"type": "ping"})

    def start_reader(
        self,
        on_telemetry: Callable[[dict[str, Any]], None],
        on_event: Optional[Callable[[dict[str, Any]], None]] = None,
        on_disconnect: Optional[Callable[[Optional[Exception]], None]] = None,
    ) -> None:
        """Spawn a background thread dispatching incoming telemetry and server events."""
        self._stop_event.clear()

        def _loop() -> None:
            err: Optional[Exception] = None
            try:
                while not self._stop_event.is_set():
                    try:
                        msg = self._recv_one()
                    except socket.timeout:
                        continue
                    if msg is None:
                        break
                    msg_type = msg.get("type")
                    if msg_type == "telemetry":
                        on_telemetry(msg)
                    elif on_event is not None:
                        on_event(msg)
            except Exception as exc:  # noqa: BLE001
                if not self._stop_event.is_set():
                    err = exc
            finally:
                if on_disconnect is not None and not self._stop_event.is_set():
                    on_disconnect(err)

        self._rx_thread = threading.Thread(
            target=_loop, name="ecat-daemon-rx", daemon=True
        )
        self._rx_thread.start()

    def close(self) -> None:
        """Stop reader thread and close TCP socket cleanly."""
        self._stop_event.set()
        sock = self._sock
        self._sock = None
        if sock is not None:
            try:
                sock.shutdown(socket.SHUT_RDWR)
            except OSError:
                pass
            try:
                sock.close()
            except OSError:
                pass
        if self._rx_thread is not None and self._rx_thread.is_alive():
            self._rx_thread.join(timeout=1.0)
        self._rx_thread = None
        self._reader = None

    def _send_raw(self, obj: dict[str, Any]) -> None:
        if self._sock is None:
            raise DaemonClientError("Client is not connected")
        line = (json.dumps(obj, separators=(",", ":")) + "\n").encode("utf-8")
        with self._write_lock:
            self._sock.sendall(line)

    def _recv_one(self) -> Optional[dict[str, Any]]:
        if self._reader is None:
            return None
        line = self._reader.readline()
        if not line:
            return None
        return json.loads(line)


def _cli_smoke_test() -> int:
    parser = argparse.ArgumentParser(
        description="Standalone authenticated smoke-test client for AIMEtherCAT-Rust ecat-daemon"
    )
    parser.add_argument("--port", type=int, default=18750)
    parser.add_argument("--token-env", default="AIM_ECAT_TOKEN")
    parser.add_argument("--token-file", default="")
    parser.add_argument("--hz", type=int, default=50)
    parser.add_argument("--samples", type=int, default=5)
    parser.add_argument("--jog-topic", default="", help="Optional WriteDJIMotor topic to test")
    parser.add_argument("--jog-cmd", type=int, default=600)
    args = parser.parse_args()

    token = resolve_auth_token(args.token_env, args.token_file)
    client = EcatDaemonClient(port=args.port, token=token)
    manifest = client.connect()
    print(
        f"Authenticated (proto v{client.protocol_version}): "
        f"{len(manifest.get('slaves', []))} slave(s), "
        f"{len(manifest.get('publishers', []))} pub(s), "
        f"{len(manifest.get('subscribers', []))} sub(s)"
    )

    received: list[dict[str, Any]] = []
    done = threading.Event()

    def _on_tel(frame: dict[str, Any]) -> None:
        received.append(frame)
        if len(received) >= args.samples:
            done.set()

    client.start_reader(on_telemetry=_on_tel)
    client.subscribe(args.hz)

    deadline = time.monotonic() + 5.0
    while not done.is_set() and time.monotonic() < deadline:
        if args.jog_topic:
            client.publish_command(
                args.jog_topic,
                "custom_msgs/msg/WriteDJIMotor",
                {"enable": [1, 0, 0, 0], "cmd": [args.jog_cmd, 0, 0, 0]},
            )
        else:
            client.heartbeat()
        time.sleep(0.02)

    if args.jog_topic:
        client.emergency_stop()
        time.sleep(0.05)

    client.close()
    if len(received) < args.samples:
        print(f"ERROR: expected {args.samples} telemetry frames, got {len(received)}")
        return 1

    last = received[-1]
    print(
        f"OK: received {len(received)} frames; last cycle={last.get('cycle_count')} "
        f"wkc={last.get('wkc')}/{last.get('expected_wkc')} all_ready={last.get('all_ready')} "
        f"topics={len(last.get('topics', []))}"
    )
    for item in last.get("topics", []):
        p = item.get("payload", {})
        print(f"  - {item.get('topic')} [{p.get('msg_type')}]: {p.get('data')}")
    return 0


if __name__ == "__main__":
    raise SystemExit(_cli_smoke_test())
