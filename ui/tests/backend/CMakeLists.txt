# The backend's decisions, with Qt Core alone: no Logos SDK, no QtRO. The pay
# flow's (src/pay_logic.*), the relay's allow-list (src/relay_logic.*) and opening a vault
# (src/vault_logic.*), what is said while reading (src/read_logic.*), opening the LEZ App
# (src/open_logic.*), selecting a LEZ account (src/select_logic.*), asking the Monero wallet app for an address to be paid at (src/share_logic.*, with the effect digest, src/effect_logic.*), asking the Monero wallet app to let zxmr_module use the reserve wallet (src/grant_logic.*), what the top of a role's page asks next (src/setup_logic.*), the time zone times are worded in (src/time_logic.*), and that every allowed call is
# dispatched (reads src/zxmr_ui_backend.cpp as text).
#   cmake -S ui/tests/backend -B build && cmake --build build && build/pay_logic_test && build/relay_logic_test && build/vault_logic_test && build/read_logic_test && build/open_logic_test && build/job_logic_test && build/select_logic_test && build/share_logic_test && build/grant_logic_test && build/setup_logic_test && build/time_logic_test && build/dispatch_test
cmake_minimum_required(VERSION 3.16)
project(ZxmrUiBackendTest LANGUAGES CXX)
set(CMAKE_CXX_STANDARD 17)
set(CMAKE_CXX_STANDARD_REQUIRED ON)
set(CMAKE_AUTOMOC ON)
find_package(Qt6 REQUIRED COMPONENTS Core Test)
foreach(t pay_logic relay_logic vault_logic read_logic open_logic job_logic select_logic grant_logic setup_logic time_logic)
    add_executable(${t}_test ${t}_test.cpp ../../src/${t}.cpp)
    target_include_directories(${t}_test PRIVATE ../../src)
    target_link_libraries(${t}_test PRIVATE Qt6::Core Qt6::Test)
    target_compile_options(${t}_test PRIVATE -Wall -Wextra -Werror)
endforeach()
# The effect digest, which the LEZ account receipt and the Monero address receipt are checked against.
target_sources(select_logic_test PRIVATE ../../src/effect_logic.cpp)
add_executable(share_logic_test share_logic_test.cpp ../../src/share_logic.cpp ../../src/effect_logic.cpp)
target_include_directories(share_logic_test PRIVATE ../../src)
target_link_libraries(share_logic_test PRIVATE Qt6::Core Qt6::Test)
target_compile_options(share_logic_test PRIVATE -Wall -Wextra -Werror)
# The grant texts word their times with the time zone helper.
target_sources(grant_logic_test PRIVATE ../../src/time_logic.cpp)
# What the top of a role's page asks next; its test also checks the answers the QML tests read.
target_compile_definitions(setup_logic_test PRIVATE SETUP_FIXTURE="${CMAKE_CURRENT_SOURCE_DIR}/../fixtures/setup_states.json")

add_executable(dispatch_test dispatch_test.cpp ../../src/relay_logic.cpp)
target_include_directories(dispatch_test PRIVATE ../../src)
target_link_libraries(dispatch_test PRIVATE Qt6::Core Qt6::Test)
target_compile_definitions(dispatch_test PRIVATE BACKEND_SOURCE="${CMAKE_CURRENT_SOURCE_DIR}/../../src/zxmr_ui_backend.cpp")
target_compile_options(dispatch_test PRIVATE -Wall -Wextra -Werror)
