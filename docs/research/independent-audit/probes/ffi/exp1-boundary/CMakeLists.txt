# CMake-first wrapper that drives Cargo for one static library (no Corrosion; see README for the
# Corrosion variant). Usage: cmake -S . -B build -G Ninja -DCMAKE_CXX_COMPILER=clang++
cmake_minimum_required(VERSION 3.22)
project(lc_ffi_probe LANGUAGES CXX)
set(CMAKE_CXX_STANDARD 20)
set(LC_CARGO_PROFILE "release" CACHE STRING "Cargo profile: dev, release or release-abort")
set(LC_CARGO_TARGET_DIR "${CMAKE_BINARY_DIR}/cargo")
if(LC_CARGO_PROFILE STREQUAL "dev")
  set(_dir debug)
else()
  set(_dir ${LC_CARGO_PROFILE})
endif()
set(LC_RUST_LIB "${LC_CARGO_TARGET_DIR}/${_dir}/liblc_ffi_probe.a")
file(GLOB_RECURSE LC_RUST_SOURCES CONFIGURE_DEPENDS ${CMAKE_SOURCE_DIR}/src/*.rs)
add_custom_command(
  OUTPUT ${LC_RUST_LIB}
  COMMAND ${CMAKE_COMMAND} -E env CARGO_TARGET_DIR=${LC_CARGO_TARGET_DIR}
          cargo build --locked --offline -j 6 --profile ${LC_CARGO_PROFILE}
          --manifest-path ${CMAKE_SOURCE_DIR}/Cargo.toml
  DEPENDS ${LC_RUST_SOURCES} ${CMAKE_SOURCE_DIR}/Cargo.toml
  USES_TERMINAL
  COMMENT "cargo build (${LC_CARGO_PROFILE})")
add_custom_target(lc_rust_build DEPENDS ${LC_RUST_LIB})
add_library(lc_rust STATIC IMPORTED)
set_target_properties(lc_rust PROPERTIES IMPORTED_LOCATION ${LC_RUST_LIB}
  INTERFACE_INCLUDE_DIRECTORIES ${CMAKE_SOURCE_DIR}/include)
add_dependencies(lc_rust lc_rust_build)
# Native libraries Rust std needs on Linux (from `cargo rustc -- --print native-static-libs`).
target_link_libraries(lc_rust INTERFACE gcc_s util rt pthread m dl c)
add_executable(ffi_host cpp/main.cpp)
target_compile_options(ffi_host PRIVATE -Wall -Wextra -Werror -g)
target_link_libraries(ffi_host PRIVATE lc_rust)
