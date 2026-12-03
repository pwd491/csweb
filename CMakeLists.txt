set(CSWEB_INCLUDE_DIR "${CMAKE_CURRENT_SOURCE_DIR}/include")
set(CSWEB_LIBRARY_PATH "" CACHE FILEPATH "Use this locally built csweb library instead of downloading a prebuilt one")

option(CSWEB_FORCE_DOWNLOAD "Re-download csweb binary even if it already exists" OFF)

# ---------------------------------------------------------------------------
# Library name and location
# ---------------------------------------------------------------------------

# Named like the client and menu libraries, POSTFIX comes from the parent
# project's LibraryNaming module.
if(NOT DEFINED POSTFIX)
    message(FATAL_ERROR "csweb: include LibraryNaming before adding this directory")
endif()

set(CSWEB_BINARY "csweb${POSTFIX}${CMAKE_SHARED_LIBRARY_SUFFIX}")

if(ANDROID)
    set(CSWEB_BINARY "lib${CSWEB_BINARY}")
    set(CSWEB_OUTPUT_DIR
        "${CMAKE_SOURCE_DIR}/android/app/src/main/jniLibs/${ANDROID_ABI}")
else()
    set(CSWEB_OUTPUT_DIR "${CMAKE_CURRENT_BINARY_DIR}")
endif()

set(CSWEB_LIBRARY "${CSWEB_OUTPUT_DIR}/${CSWEB_BINARY}")
file(MAKE_DIRECTORY "${CSWEB_OUTPUT_DIR}")

# ---------------------------------------------------------------------------
# Local or prebuilt binary
# ---------------------------------------------------------------------------

if(CSWEB_LIBRARY_PATH)
    if(NOT EXISTS "${CSWEB_LIBRARY_PATH}")
        message(FATAL_ERROR "CSWEB_LIBRARY_PATH does not exist: ${CSWEB_LIBRARY_PATH}")
    endif()
    configure_file("${CSWEB_LIBRARY_PATH}" "${CSWEB_LIBRARY}" COPYONLY)
else()
    if(NOT Python_EXECUTABLE)
        find_package(Python REQUIRED COMPONENTS Interpreter)
    endif()

    set(CSWEB_DOWNLOAD_SCRIPT "${CMAKE_CURRENT_SOURCE_DIR}/scripts/csweb_lib_download.py")
    set_property(DIRECTORY APPEND PROPERTY CMAKE_CONFIGURE_DEPENDS "${CSWEB_DOWNLOAD_SCRIPT}")

    set(CSWEB_DOWNLOAD_ARGS
        --file "${CSWEB_BINARY}"
        --output "${CSWEB_LIBRARY}")

    if(CSWEB_FORCE_DOWNLOAD)
        list(APPEND CSWEB_DOWNLOAD_ARGS --force)
    endif()

    execute_process(
        COMMAND "${Python_EXECUTABLE}" "${CSWEB_DOWNLOAD_SCRIPT}" ${CSWEB_DOWNLOAD_ARGS}
        RESULT_VARIABLE CSWEB_DOWNLOAD_RESULT
    )

    if(CSWEB_DOWNLOAD_RESULT EQUAL 2)
        # no prebuilt binary for this platform, not cached, so it's enough
        # to set CSWEB_LIBRARY_PATH and reconfigure
        message(WARNING "csweb: no prebuilt ${CSWEB_BINARY}, set CSWEB_LIBRARY_PATH to a locally built one")
        set(BUILD_CSWEB OFF PARENT_SCOPE)
        return()
    elseif(NOT CSWEB_DOWNLOAD_RESULT EQUAL 0)
        message(FATAL_ERROR "Failed to download ${CSWEB_BINARY}")
    endif()
endif()

# ---------------------------------------------------------------------------
# Android: libc++_shared.so (required by the prebuilt library)
# ---------------------------------------------------------------------------

if(ANDROID)
    find_library(CSWEB_LIBCXX_SHARED c++_shared)
    if(NOT CSWEB_LIBCXX_SHARED)
        message(FATAL_ERROR "csweb: libc++_shared.so not found in the NDK")
    endif()

    configure_file("${CSWEB_LIBCXX_SHARED}" "${CSWEB_OUTPUT_DIR}/libc++_shared.so" COPYONLY)
endif()

# ---------------------------------------------------------------------------
# Target
# ---------------------------------------------------------------------------

add_library(csweb INTERFACE)
add_library(csweb::csweb ALIAS csweb)

target_include_directories(csweb INTERFACE "${CSWEB_INCLUDE_DIR}")

set(CSWEB_INCLUDE_DIR "${CSWEB_INCLUDE_DIR}" PARENT_SCOPE)
set(CSWEB_LIBRARY "${CSWEB_LIBRARY}" PARENT_SCOPE)
set(CSWEB_BINARY  "${CSWEB_BINARY}"  PARENT_SCOPE)

if(NOT ANDROID)
    install(
        FILES "${CSWEB_LIBRARY}"
        DESTINATION "${GAME_DIR}/${CLIENT_INSTALL_DIR}/")
endif()
