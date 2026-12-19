# The backend's decisions, with Qt Core alone: no Logos SDK, no QtRO. The pay
# flow's (src/pay_logic.*), the relay's allow-list (src/relay_logic.*) and opening a vault
# (src/vault_logic.*), what is said while reading (src/read_logic.*), opening the LEZ Wallet app
# (src/open_logic.*), selecting a LEZ account (src/select_logic.*), asking the Monero wallet app to let zxmr_module use the reserve wallet (src/grant_logic.*), and that every allowed call is
# dispatched (reads src/zxmr_ui_backend.cpp as text).
#   cmake -S ui/tests/backend -B build && cmake --build build && build/pay_logic_test && build/relay_logic_test && build/vault_logic_test && build/read_logic_test && build/open_logic_test && build/job_logic_test && build/select_logic_test && build/grant_logic_test && build/dispatch_test
cmake_minimum_required(VERSION 3.16)
project(ZxmrUiBackendTest LANGUAGES CXX)
set(CMAKE_CXX_STANDARD 17)
set(CMAKE_CXX_STANDARD_REQUIRED ON)
set(CMAKE_AUTOMOC ON)
find_package(Qt6 REQUIRED COMPONENTS Core Test)
foreach(t pay_logic relay_logic vault_logic read_logic open_logic job_logic select_logic grant_logic)
    add_executable(${t}_test ${t}_test.cpp ../../src/${t}.cpp)
    target_include_directories(${t}_test PRIVATE ../../src)
    target_link_libraries(${t}_test PRIVATE Qt6::Core Qt6::Test)
    target_compile_options(${t}_test PRIVATE -Wall -Wextra -Werror)
endforeach()

add_executable(dispatch_test dispatch_test.cpp ../../src/relay_logic.cpp)
target_include_directories(dispatch_test PRIVATE ../../src)
target_link_libraries(dispatch_test PRIVATE Qt6::Core Qt6::Test)
target_compile_definitions(dispatch_test PRIVATE BACKEND_SOURCE="${CMAKE_CURRENT_SOURCE_DIR}/../../src/zxmr_ui_backend.cpp")
target_compile_options(dispatch_test PRIVATE -Wall -Wextra -Werror)
