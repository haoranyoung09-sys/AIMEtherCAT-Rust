cmake_minimum_required(VERSION 3.8)
project(custom_msgs)

find_package(ament_cmake REQUIRED)
find_package(rosidl_default_generators REQUIRED)

rosidl_generate_interfaces(${PROJECT_NAME}
  "msg/ReadDJIRC.msg"
  "msg/ReadVT13RC.msg"
  "msg/ReadSBUSRC.msg"
  "msg/ReadSuperCap.msg"
  "msg/WriteSuperCap.msg"
  "msg/ReadMS5837BA30.msg"
  "msg/ReadCANPMU.msg"
  "msg/ReadDJIMotor.msg"
  "msg/WriteDJIMotor.msg"
  "msg/ReadDmMotor.msg"
  "msg/WriteDmMotorMit.msg"
  "msg/WriteDmMotorPosSpeed.msg"
  "msg/WriteDmMotorSpeed.msg"
  "msg/ReadDDMotor.msg"
  "msg/WriteDDMotor.msg"
  "msg/ReadLkMotor.msg"
  "msg/ReadLkMotorMulti.msg"
  "msg/WriteLkMotorCurrent.msg"
  "msg/WriteLkMotorSpeed.msg"
  "msg/WriteLkMotorPos.msg"
  "msg/WriteLkMotorPosSpeed.msg"
  "msg/WriteLkMotorSinglePos.msg"
  "msg/WriteLkMotorSinglePosSpeed.msg"
  "msg/WriteLkMotorMultiCurrent.msg"
  "msg/WriteDSHOT.msg"
  "msg/WriteOnBoardPWM.msg"
  "msg/WriteExternalPWM.msg"
)

ament_export_dependencies(rosidl_default_runtime)
ament_package()
