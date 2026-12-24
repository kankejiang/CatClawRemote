# 由 windows/CMakeLists.txt 调用：按 Flutter 构建配置构建 mz_ffi 并将 mz_ffi.dll
# 复制到可执行文件同目录（T4.3 / FD-6）。
if(MZ_CONFIG STREQUAL "Debug")
  set(MZ_FFI_PROFILE_ARGS "")
  set(MZ_FFI_PROFILE_DIR "debug")
else()
  set(MZ_FFI_PROFILE_ARGS "--release")
  set(MZ_FFI_PROFILE_DIR "release")
endif()

execute_process(
  COMMAND "${CMAKE_COMMAND}" -E env "CARGO_TARGET_DIR=${MZ_FFI_TARGET_DIR}"
          "${MZ_CARGO_EXECUTABLE}" build -p mz-ffi ${MZ_FFI_PROFILE_ARGS}
  WORKING_DIRECTORY "${MZ_WORKSPACE_DIR}"
  RESULT_VARIABLE MZ_FFI_RESULT)
if(NOT MZ_FFI_RESULT EQUAL 0)
  message(FATAL_ERROR "构建 mz_ffi 失败: cargo exit ${MZ_FFI_RESULT}")
endif()

file(COPY "${MZ_FFI_TARGET_DIR}/${MZ_FFI_PROFILE_DIR}/mz_ffi.dll"
     DESTINATION "${MZ_FFI_OUTPUT_DIR}")
