from glob import glob
import os
from setuptools import find_packages, setup

package_name = "aim_ecat_ros2_bridge"

setup(
    name=package_name,
    version="0.1.0",
    packages=find_packages(exclude=["test"]),
    data_files=[
        ("share/ament_index/resource_index/packages", ["resource/" + package_name]),
        ("share/" + package_name, ["package.xml"]),
        (os.path.join("share", package_name, "launch"), glob("launch/*.launch.py")),
        (os.path.join("share", package_name, "config"), glob("config/*.xml")),
    ],
    install_requires=["setuptools"],
    zip_safe=True,
    maintainer="AIM Robotics Team",
    maintainer_email="aim-robotics@example.com",
    description="ROS 2 bridge node for AIMEtherCAT-Rust ecat-daemon",
    license="MIT OR Apache-2.0",
    entry_points={
        "console_scripts": [
            "ecat_bridge_node = aim_ecat_ros2_bridge.bridge_node:main",
        ],
    },
)
