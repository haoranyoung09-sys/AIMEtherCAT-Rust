#include <chrono>
#include <memory>
#include <string>

#include "custom_msgs/msg/read_dji_motor.hpp"
#include "custom_msgs/msg/write_dji_motor.hpp"
#include "rclcpp/rclcpp.hpp"
#include "sensor_msgs/msg/imu.hpp"

using namespace std::chrono_literals;

class InfantryDebugNode : public rclcpp::Node {
public:
  InfantryDebugNode() : Node("aim_ecat_cpp_debug_node") {
    this->declare_parameter<std::string>("motor_read_topic", "/ecat/sn4587574/app1/read");
    this->declare_parameter<std::string>("motor_write_topic", "/ecat/sn4587574/app1/write");
    this->declare_parameter<std::string>("imu_topic", "/ecat/sn4587574/app2/read");
    this->declare_parameter<int>("jog_cmd", 400);

    const auto read_topic = this->get_parameter("motor_read_topic").as_string();
    const auto write_topic = this->get_parameter("motor_write_topic").as_string();
    const auto imu_topic = this->get_parameter("imu_topic").as_string();
    jog_cmd_ = static_cast<int16_t>(this->get_parameter("jog_cmd").as_int());

    auto sensor_qos = rclcpp::SensorDataQoS();
    motor_sub_ = this->create_subscription<custom_msgs::msg::ReadDJIMotor>(
        read_topic, sensor_qos,
        [this](const custom_msgs::msg::ReadDJIMotor::SharedPtr msg) {
          last_rpm_ = msg->rpm[0];
          last_ecd_ = msg->ecd[0];
        });

    imu_sub_ = this->create_subscription<sensor_msgs::msg::Imu>(
        imu_topic, sensor_qos,
        [this](const sensor_msgs::msg::Imu::SharedPtr msg) {
          last_az_ = msg->linear_acceleration.z;
        });

    motor_pub_ = this->create_publisher<custom_msgs::msg::WriteDJIMotor>(write_topic, 1);

    timer_ = this->create_wall_timer(20ms, [this]() { on_timer(); });
    RCLCPP_INFO(this->get_logger(), "C++ ROS 2 debug node started (pub=%s, sub=%s)",
                write_topic.c_str(), read_topic.c_str());
  }

  ~InfantryDebugNode() override {
    custom_msgs::msg::WriteDJIMotor stop{};
    stop.enable = {0, 0, 0, 0};
    stop.cmd = {0, 0, 0, 0};
    if (motor_pub_) {
      motor_pub_->publish(stop);
    }
  }

private:
  void on_timer() {
    custom_msgs::msg::WriteDJIMotor cmd{};
    cmd.enable = {1, 0, 0, 0};
    cmd.cmd = {jog_cmd_, 0, 0, 0};
    motor_pub_->publish(cmd);

    if (++ticks_ % 25 == 0) {
      RCLCPP_INFO(this->get_logger(), "M1 ecd=%u rpm=%d | IMU az=%.2f m/s^2",
                  last_ecd_, last_rpm_, last_az_);
    }
  }

  int16_t jog_cmd_{400};
  uint64_t ticks_{0};
  uint16_t last_ecd_{0};
  int16_t last_rpm_{0};
  double last_az_{0.0};

  rclcpp::Subscription<custom_msgs::msg::ReadDJIMotor>::SharedPtr motor_sub_;
  rclcpp::Subscription<sensor_msgs::msg::Imu>::SharedPtr imu_sub_;
  rclcpp::Publisher<custom_msgs::msg::WriteDJIMotor>::SharedPtr motor_pub_;
  rclcpp::TimerBase::SharedPtr timer_;
};

int main(int argc, char **argv) {
  rclcpp::init(argc, argv);
  rclcpp::spin(std::make_shared<InfantryDebugNode>());
  rclcpp::shutdown();
  return 0;
}
