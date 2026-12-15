cmake_minimum_required(VERSION 3.16)
project(aim_cpp_ffi_demo LANGUAGES CXX)

set(CMAKE_CXX_STANDARD 17)
set(CMAKE_CXX_STANDARD_REQUIRED ON)

set(AIM_ROOT "${CMAKE_CURRENT_SOURCE_DIR}/../..")

add_executable(aim_cpp_ffi_demo src/main.cpp)
target_include_directories(aim_cpp_ffi_demo PRIVATE "${AIM_ROOT}/bridges/aim-ffi-c/include")
target_link_directories(aim_cpp_ffi_demo PRIVATE "${AIM_ROOT}/target/release")
target_link_libraries(aim_cpp_ffi_demo PRIVATE aim_ffi_c)
