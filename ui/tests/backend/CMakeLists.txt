# The pay flow's decisions (src/pay_logic.*), with Qt Core alone: no Logos SDK, no QtRO.
#   cmake -S ui/tests/backend -B build && cmake --build build && build/pay_logic_test
cmake_minimum_required(VERSION 3.16)
project(ZxmrUiBackendTest LANGUAGES CXX)
set(CMAKE_CXX_STANDARD 17)
set(CMAKE_CXX_STANDARD_REQUIRED ON)
set(CMAKE_AUTOMOC ON)
find_package(Qt6 REQUIRED COMPONENTS Core Test)
add_executable(pay_logic_test pay_logic_test.cpp ../../src/pay_logic.cpp)
target_include_directories(pay_logic_test PRIVATE ../../src)
target_link_libraries(pay_logic_test PRIVATE Qt6::Core Qt6::Test)
target_compile_options(pay_logic_test PRIVATE -Wall -Wextra -Werror)
