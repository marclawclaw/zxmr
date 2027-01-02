cmake_minimum_required(VERSION 3.14)
project(ZxmrUiPlugin LANGUAGES CXX)

if(DEFINED ENV{LOGOS_MODULE_BUILDER_ROOT})
    include($ENV{LOGOS_MODULE_BUILDER_ROOT}/cmake/LogosModule.cmake)
else()
    message(FATAL_ERROR "LogosModule.cmake not found. Set LOGOS_MODULE_BUILDER_ROOT.")
endif()

file(READ "${CMAKE_CURRENT_SOURCE_DIR}/metadata.json" METADATA_JSON)
# Quoted: the description has a semicolon, which would split the argument.
string(JSON MODULE_NAME GET "${METADATA_JSON}" name)

# The view is QML (qml/); its backend module, zxmr_ui_backend, asks the Monero
# wallet app through intents_module and relays the view's calls to the core
# modules (src/zxmr_ui.rep).
logos_module(
    NAME ${MODULE_NAME}
    REP_FILE src/zxmr_ui.rep
    SOURCES
        src/zxmr_ui_backend.h
        src/zxmr_ui_backend.cpp
        src/pay_logic.h
        src/pay_logic.cpp
        src/payout_logic.h
        src/payout_logic.cpp
        src/relay_logic.h
        src/relay_logic.cpp
        src/vault_logic.h
        src/vault_logic.cpp
        src/read_logic.h
        src/read_logic.cpp
        src/open_logic.h
        src/open_logic.cpp
        src/select_logic.h
        src/select_logic.cpp
        src/token_logic.h
        src/token_logic.cpp
        src/grant_logic.h
        src/grant_logic.cpp
        src/setup_logic.h
        src/setup_logic.cpp
        src/job_logic.h
        src/job_logic.cpp
        src/time_logic.h
        src/time_logic.cpp
    INCLUDE_DIRS
        src
)
