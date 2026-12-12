# The backend's decisions, with Qt Core alone: no Logos SDK, no QtRO. The pay
# flow's (src/pay_logic.*), the relay's allow-list (src/relay_logic.*) and opening a vault
# (src/vault_logic.*).
#   cmake -S ui/tests/backend -B build && cmake --build build && build/pay_logic_test && build/relay_logic_test && build/vault_logic_test
cmake_minimum_required(VERSION 3.16)
project(ZxmrUiBackendTest LANGUAGES CXX)
set(CMAKE_CXX_STANDARD 17)
set(CMAKE_CXX_STANDARD_REQUIRED ON)
set(CMAKE_AUTOMOC ON)
find_package(Qt6 REQUIRED COMPONENTS Core Test)
foreach(t pay_logic relay_logic vault_logic)
    add_executable(${t}_test ${t}_test.cpp ../../src/${t}.cpp)
    target_include_directories(${t}_test PRIVATE ../../src)
    target_link_libraries(${t}_test PRIVATE Qt6::Core Qt6::Test)
    target_compile_options(${t}_test PRIVATE -Wall -Wextra -Werror)
endforeach()
