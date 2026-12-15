cmake_minimum_required(VERSION 3.8)
project(aim_ecat_cpp_example)

if(CMAKE_COMPILER_IS_GNUCXX OR CMAKE_CXX_COMPILER_ID MATCHES "Clang")
  add_compile_options(-Wall -Wextra -Wpedantic)
endif()

set(CMAKE_CXX_STANDARD 17)
set(CMAKE_CXX_STANDARD_REQUIRED ON)

find_package(ament_cmake REQUIRED)
find_package(rclcpp REQUIRED)
find_package(sensor_msgs REQUIRED)
find_package(std_msgs REQUIRED)
find_package(custom_msgs REQUIRED)

add_executable(infantry_debug_node src/infantry_debug_node.cpp)
ament_target_dependencies(infantry_debug_node
  rclcpp
  sensor_msgs
  std_msgs
  custom_msgs
)

install(TARGETS infantry_debug_node
  DESTINATION lib/${PROJECT_NAME}
)

ament_package()
