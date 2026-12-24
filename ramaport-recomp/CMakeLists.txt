cmake_minimum_required(VERSION 3.20)
project(RamaPortGame
    VERSION 0.1.0
    LANGUAGES C CXX
    DESCRIPTION "RamaPort — Cars: Race-O-Rama (BLUS30319) static recompilation"
)

# ---------------------------------------------------------------------------
# Standards
# ---------------------------------------------------------------------------
set(CMAKE_C_STANDARD 17)
set(CMAKE_C_STANDARD_REQUIRED ON)
set(CMAKE_CXX_STANDARD 20)
set(CMAKE_CXX_STANDARD_REQUIRED ON)

# Prefer Ninja if available
if(NOT CMAKE_GENERATOR MATCHES "Ninja" AND NOT DEFINED ENV{CMAKE_GENERATOR})
    message(STATUS "Tip: use -G Ninja for faster builds")
endif()

# ---------------------------------------------------------------------------
# The two directories this project is built from
# ---------------------------------------------------------------------------
# PS3RECOMP_DIR is the toolkit checkout: include/, runtime/, libs/, tools/.
# RECOMP_DIR is where the lifter's output for THIS game lives. They are
# separate on purpose -- a port keeps its generated code in its own tree and
# points at whatever toolkit checkout it is building against:
#
#   cmake -B build -G Ninja \
#         -DPS3RECOMP_DIR=/path/to/ps3recomp \
#         -DRECOMP_DIR=/path/to/my_game/recompiled
#
if(NOT DEFINED PS3RECOMP_DIR)
    get_filename_component(PS3RECOMP_DIR "${CMAKE_CURRENT_SOURCE_DIR}/../ps3recomp" ABSOLUTE)
endif()
get_filename_component(PS3RECOMP_DIR "${PS3RECOMP_DIR}" ABSOLUTE)

set(RECOMP_DIR "${CMAKE_CURRENT_SOURCE_DIR}/recompiled" CACHE PATH
    "Directory holding the lifter's output: ppu_recomp.h and the lifted sources")
get_filename_component(RECOMP_DIR "${RECOMP_DIR}" ABSOLUTE)

message(STATUS "ps3recomp SDK:   ${PS3RECOMP_DIR}")
message(STATUS "Lifted output:   ${RECOMP_DIR}")

if(NOT EXISTS "${RECOMP_DIR}/ppu_recomp.h")
    message(FATAL_ERROR
        "No ppu_recomp.h in ${RECOMP_DIR}.\n"
        "That header and the lifted sources beside it are what "
        "tools/ppu_lifter.py writes. Run the lifter, drop its output there, "
        "or point -DRECOMP_DIR= at wherever it already is.")
endif()

# The lifted translation units. A game's lift is hundreds of generated files,
# so they are globbed rather than listed; re-run CMake after a fresh lift.
file(GLOB RECOMP_SOURCES CONFIGURE_DEPENDS
    "${RECOMP_DIR}/*.c"
    "${RECOMP_DIR}/*.cpp"
)
if(NOT RECOMP_SOURCES)
    message(FATAL_ERROR
        "${RECOMP_DIR} has a ppu_recomp.h but no .c or .cpp beside it. The "
        "lifted functions and the function table live in those; without them "
        "there is nothing to run.")
endif()
# The title's camera and flip routines are direct calls within the lifted code.
# Stage only their translation unit, keeping the private lifter output reusable.
find_package(Python3 COMPONENTS Interpreter REQUIRED)
foreach(unit IN ITEMS 001 002)
    set(display_lift "${RECOMP_DIR}/ppu_recomp_${unit}.cpp")
    set(patched_display_lift "${CMAKE_CURRENT_BINARY_DIR}/ramaport_display_${unit}.cpp")
    add_custom_command(OUTPUT "${patched_display_lift}"
        COMMAND "${Python3_EXECUTABLE}" "${CMAKE_CURRENT_SOURCE_DIR}/patch_camera_and_flip.py"
                "${display_lift}" "${patched_display_lift}" "${unit}"
        DEPENDS "${display_lift}" "${CMAKE_CURRENT_SOURCE_DIR}/patch_camera_and_flip.py"
        VERBATIM)
    list(REMOVE_ITEM RECOMP_SOURCES "${display_lift}")
    list(APPEND RECOMP_SOURCES "${patched_display_lift}")
endforeach()
list(LENGTH RECOMP_SOURCES RECOMP_SOURCE_COUNT)
message(STATUS "Lifted sources:  ${RECOMP_SOURCE_COUNT} file(s)")

# ---------------------------------------------------------------------------
# ps3recomp runtime library
# ---------------------------------------------------------------------------
# Built from source as a subdirectory rather than imported as a prebuilt
# archive. A static library carries none of its own link requirements, so an
# imported one arrives without SDL2, pthreads, the Metal frameworks or the
# Winsock/XInput imports -- the link then fails on every platform for a
# different reason. add_subdirectory hands all of that over with the target.
# Require SDL3 on Windows when the bundled sdl3/ folder is present so DualSense / DualShock 4 support is never silently dropped.
if(WIN32 AND EXISTS "${PS3RECOMP_DIR}/../sdl3/include/SDL3/SDL_gamepad.h")
    set(PORT_REQUIRE_SDL3 ON CACHE BOOL "Require SDL3 PlayStation / Steam gamepad support" FORCE)
endif()
add_subdirectory("${PS3RECOMP_DIR}" "${CMAKE_BINARY_DIR}/ps3recomp_sdk"
                 EXCLUDE_FROM_ALL)

# ---------------------------------------------------------------------------
# The HLE NID table
# ---------------------------------------------------------------------------
# Maps each firmware import NID onto the handler in the runtime that answers
# it. A port may keep a hand-curated one beside its lift; otherwise generate
# the canonical every-module table, which is what the toolkit's own boot
# harness uses.
if(EXISTS "${RECOMP_DIR}/ppu_hle_nids.cpp")
    set(HLE_NID_TABLE "${RECOMP_DIR}/ppu_hle_nids.cpp")
    message(STATUS "HLE NID table:   ${HLE_NID_TABLE}")
else()
    find_package(Python3 COMPONENTS Interpreter REQUIRED)
    set(HLE_NID_TABLE "${CMAKE_CURRENT_BINARY_DIR}/ppu_hle_nids.cpp")
    add_custom_command(
        OUTPUT "${HLE_NID_TABLE}"
        COMMAND "${Python3_EXECUTABLE}"
                "${PS3RECOMP_DIR}/tools/gen_hle_nids.py"
                --out "${HLE_NID_TABLE}" --all
        DEPENDS "${PS3RECOMP_DIR}/tools/gen_hle_nids.py"
                "${PS3RECOMP_DIR}/tools/nid_database.py"
        COMMENT "Generating the HLE NID -> handler table")
    message(STATUS "HLE NID table:   generated (every module)")
endif()

# ---------------------------------------------------------------------------
# The game executable
# ---------------------------------------------------------------------------
# The PPU boot scaffold is compiled here rather than taken from the runtime
# library: every one of these files #includes the lifter's per-game
# ppu_recomp.h, so they can only be built against a particular lift.
set(PS3RECOMP_SCAFFOLD
    "${PS3RECOMP_DIR}/runtime/ppu/ppu_loader.cpp"
    "${PS3RECOMP_DIR}/runtime/ppu/ppu_hle.cpp"
    "${PS3RECOMP_DIR}/runtime/ppu/ppu_fs.cpp"
    "${PS3RECOMP_DIR}/runtime/ppu/ppu_sysprx.cpp"
)

# ---------------------------------------------------------------------------
# Lifted SPU images (optional)
# ---------------------------------------------------------------------------
# A title that runs SPU work gets its images lifted into <SPU_DIR>/<image>/ by
# tools/spu_lifter.py, with a registration TU generated by
# tools/build_spu_workloads.py. cellSpurs dispatches them by content
# fingerprint, so the generated table is keyed to the images THIS build ships:
# a table generated from another release registers signatures that can never
# match, which is worse than shipping none. Both the table and the job-module
# registry self-register from constructors and are therefore optional -- a tree
# that has not lifted its SPU images yet configures and links without them.
set(SPU_DIR "${CMAKE_CURRENT_SOURCE_DIR}/spu" CACHE PATH
    "Directory holding the lifted SPU images (<SPU_DIR>/<image>/spu_recomp.c)")
option(PORT_ENABLE_SPU "Compile and register the title's lifted SPU images" ON)

set(SPU_SOURCES "")
if(PORT_ENABLE_SPU)
    file(GLOB SPU_LIFTED CONFIGURE_DEPENDS "${SPU_DIR}/*/spu_recomp.c")
    if(SPU_LIFTED)
        # Both the baseline TU and the register-cached TU must use the SPU lane
        # assigned by jm2. Older private lifts carried a serial round-robin override.
        set(geom_dir "${SPU_DIR}/cars3_job0_edgegeom")
        set(geom_raw "${geom_dir}/spu_recomp.c")
        set(geom_stage "${CMAKE_CURRENT_BINARY_DIR}/geometry_lift")
        set(geom_input "${geom_stage}/edge/spu_recomp.c")
        if(EXISTS "${geom_raw}")
            set_property(DIRECTORY APPEND PROPERTY CMAKE_CONFIGURE_DEPENDS "${geom_raw}")
            file(READ "${geom_raw}" geom_code)
            string(REGEX REPLACE "static unsigned next_lane;[ \t\r\n]+ctx->spu_id = 1 [+] [(]__atomic_fetch_add[(]&next_lane, 1u, __ATOMIC_RELAXED[)] & 3u[)];"
                           "/* The job manager has already assigned ctx->spu_id. */" geom_code "${geom_code}")
            file(GENERATE OUTPUT "${geom_input}" CONTENT "${geom_code}")
            list(REMOVE_ITEM SPU_LIFTED "${geom_raw}")
            list(APPEND SPU_LIFTED "${geom_input}")
            configure_file("${geom_dir}/spu_recomp.h" "${geom_stage}/edge/spu_recomp.h" COPYONLY)
            # Only computed branches reach these blocks, so function discovery misses them. Without them the
            # skinning loops of the crowd run in the SPU interpreter: correct, but far slower.
            foreach(entry 01DF4 01E1C 01E44 01E64 044B8 04554 04F30 04F48 04F78)
                if(NOT geom_code MATCHES "spu_func_000${entry}[(]spu_context[*] ctx[)] {")
                    message(WARNING "cars3_job0_edgegeom has no function at 0x${entry}; see README.md")
                endif()
            endforeach()
        endif()
        list(LENGTH SPU_LIFTED SPU_IMAGE_COUNT)
        message(STATUS "Lifted SPU:      ${SPU_IMAGE_COUNT} image(s)")
        # The musttail indirect-branch fast path. Excluded from the runtime
        # library on purpose (see the SDK root CMakeLists): it must be built
        # here, by clang, or the tail call degrades to a plain call and a guest
        # loop that branches indirectly walks the thread stack off its guard
        # page a few thousand iterations in.
        list(APPEND SPU_SOURCES ${SPU_LIFTED}
             "${PS3RECOMP_DIR}/runtime/spu/spu_dispatch_mt.c")
        # Generated beside the lift; each is present only once its generator
        # has been run, so each is included only if it is actually here.
        foreach(gen IN ITEMS spu_workloads.c jobmods_register.c taskset_policy_bytes.c)
            if(EXISTS "${SPU_DIR}/${gen}")
                list(APPEND SPU_SOURCES "${SPU_DIR}/${gen}")
            else()
                message(STATUS "  (no ${gen} -- not registered)")
            endif()
        endforeach()
    else()
        message(STATUS "Lifted SPU:      none found in ${SPU_DIR}")
    endif()
endif()

set(WIN32_ICON_RC "")
if(WIN32 AND EXISTS "${CMAKE_CURRENT_SOURCE_DIR}/ramaport.rc")
    enable_language(RC)
    set(WIN32_ICON_RC "${CMAKE_CURRENT_SOURCE_DIR}/ramaport.rc")
    set_property(SOURCE "${WIN32_ICON_RC}" APPEND PROPERTY OBJECT_DEPENDS "${CMAKE_CURRENT_SOURCE_DIR}/ramaport.ico")
endif()

add_executable(${PROJECT_NAME}
    title_display.cpp
    auto_scale.cpp
    main.cpp
    stubs.cpp
    ${PS3RECOMP_SCAFFOLD}
    ${HLE_NID_TABLE}
    ${RECOMP_SOURCES}
    ${SPU_SOURCES}
    ${WIN32_ICON_RC}
)

# The lifted SPU sources use bare #include "spu_context.h". Scope that include
# directory (and their flags) to those TUs alone: adding it to the whole target
# changes the compile command of every lifted PPU TU, and those are large enough
# that the needless rebuild is measured in tens of minutes.
#   SPU_USE_DISPATCH_MT -- route SPU_IB_DISPATCH through the musttail path.
#   -O2                 -- the target-wide -O1 exists for the huge PPU TUs; the
#                          SPU sources are small and decode-hot, so they get
#                          full optimization. The last -O on the line wins.
if(SPU_SOURCES)
    set_source_files_properties(${SPU_SOURCES} PROPERTIES
        INCLUDE_DIRECTORIES "${PS3RECOMP_DIR}/runtime/spu"
        COMPILE_DEFINITIONS SPU_USE_DISPATCH_MT)
    if(NOT MSVC OR CMAKE_CXX_COMPILER_ID MATCHES "Clang")
        set_source_files_properties(${SPU_SOURCES} PROPERTIES COMPILE_OPTIONS "-O2")
        # Use the same x86 shuffle instructions as ps3recomp_runtime for geometry jobs.
        if(CMAKE_SYSTEM_PROCESSOR MATCHES "^(AMD64|amd64|x86_64)$")
            set_property(SOURCE ${SPU_SOURCES} APPEND PROPERTY COMPILE_OPTIONS -msse4.1)
        endif()
    endif()
endif()

# Dispatch the hot geometry image once per SPU job. The baseline build remains
# usable on SSE4.1 hosts; AVX2/FMA hosts can inline fused vector operations.
if(PORT_ENABLE_SPU AND CMAKE_C_COMPILER_ID MATCHES "Clang|GNU" AND CMAKE_SYSTEM_PROCESSOR MATCHES "^(AMD64|amd64|x86_64)$"
        AND EXISTS "${geom_dir}/spu_recomp.c" AND EXISTS "${SPU_DIR}/spu_workloads.c")
    set(geom_entry cars3_job0_edgegeom_spu_func_00000000)
    set(geom_register cars3_job0_edgegeom_spu_recomp_register)
    set_property(SOURCE "${geom_input}" APPEND PROPERTY COMPILE_DEFINITIONS
        "${geom_entry}=${geom_entry}_baseline" "${geom_register}=${geom_register}_baseline")
    set_property(DIRECTORY APPEND PROPERTY CMAKE_CONFIGURE_DEPENDS "${geom_dir}/spu_recomp.h")
    file(STRINGS "${geom_dir}/spu_recomp.h" geom_symbols REGEX "^void cars3_job0_edgegeom_spu_")
    set(geom_src "")
    foreach(decl IN LISTS geom_symbols)
        string(REGEX MATCH "cars3_job0_edgegeom_spu_[A-Za-z0-9_]+" sym "${decl}")
        string(APPEND geom_src "#define ${sym} ${sym}_avx2\n")
    endforeach()
    set(geom_fast "${CMAKE_CURRENT_BINARY_DIR}/edgegeom_avx2.c")
    find_package(Python3 COMPONENTS Interpreter REQUIRED)
    set(geom_cached "${geom_stage}/edge/spu_recomp_rc.c")
    add_custom_command(OUTPUT "${geom_cached}"
        COMMAND "${Python3_EXECUTABLE}" "${PS3RECOMP_DIR}/tools/spu_regcache.py" "${geom_stage}" --plain
        DEPENDS "${geom_input}" "${PS3RECOMP_DIR}/tools/spu_regcache.py"
        VERBATIM)
    file(GENERATE OUTPUT "${geom_fast}" CONTENT "${geom_src}#include \"${geom_cached}\"\n")
    # Vector helpers for compares, conversions and bit shifts (bit-identical); keep the reference FI rounding.
    set_source_files_properties("${geom_fast}" PROPERTIES COMPILE_DEFINITIONS "SPU_USE_DISPATCH_MT;SPU_HELPERS_V130_KEEP_FI"
        COMPILE_OPTIONS "-O2;-mavx2;-mfma;-ffp-contract=off" OBJECT_DEPENDS "${geom_cached}"
        INCLUDE_DIRECTORIES "${geom_dir}")
    target_sources(${PROJECT_NAME} PRIVATE geometry_dispatch.c "${geom_fast}")
endif()

# app.rc carries the icon, the version block and the manifest, and needs a
# resource compiler. Listing it as a source on a host that has none is not a
# link error, it is a "no rule to make" for a file nothing can consume.
if(WIN32 AND EXISTS "${CMAKE_CURRENT_SOURCE_DIR}/app.rc")
    target_sources(${PROJECT_NAME} PRIVATE "${CMAKE_CURRENT_SOURCE_DIR}/app.rc")
endif()

target_include_directories(${PROJECT_NAME} PRIVATE
    "${RECOMP_DIR}"                            # the generated ppu_recomp.h
    "${PS3RECOMP_DIR}/include"
    "${PS3RECOMP_DIR}/runtime/ppu"
    "${PS3RECOMP_DIR}/runtime/spu"
    "${PS3RECOMP_DIR}/runtime/memory"
    "${PS3RECOMP_DIR}/runtime/syscalls"
    "${PS3RECOMP_DIR}/runtime/platform"        # win32_compat.h and friends
    "${PS3RECOMP_DIR}/libs/video"
    "${CMAKE_CURRENT_SOURCE_DIR}"
)

target_link_libraries(${PROJECT_NAME} PRIVATE
    ps3recomp_runtime
)

# The runtime is C++, and on Apple also Objective-C. Letting CMake infer the
# link language from the generated C would leave the C++ standard library out.
set_target_properties(${PROJECT_NAME} PROPERTIES LINKER_LANGUAGE CXX)

# Windows system import libraries. dbghelp symbolizes crash-handler addresses
# against the PDB, user32 and gdi32 are what the backend's window and its GDI
# present are made of, and winmm is timeBeginPeriod. None of the four names
# anything a POSIX linker can find; the D3D12 backend's own imports come in
# through the #pragma comment(lib) in libs/video/rsx_d3d12_backend.c.
if(WIN32)
    target_link_libraries(${PROJECT_NAME} PRIVATE
        dbghelp
        user32
        gdi32
        winmm
        synchronization
        d3d12
        dxgi
        d3dcompiler
        ws2_32
        ole32
        uuid
    )
endif()

# ---------------------------------------------------------------------------
# Compiler-specific flags
# ---------------------------------------------------------------------------
if(CMAKE_CXX_COMPILER_ID MATCHES "Clang|GNU")
    target_compile_options(${PROJECT_NAME} PRIVATE
        -Wall -Wextra -Wno-unused-parameter
        -fno-strict-aliasing
    )
elseif(MSVC)
    target_compile_options(${PROJECT_NAME} PRIVATE
        /W3 /wd4100 /wd4244 /wd4267
        /Zc:__cplusplus         # report correct __cplusplus value
        # ppu_recomp.h defines PPU_FENCE, the lowering of the guest's
        # sync/lwsync/eieio/isync, and in C that is <stdatomic.h>. The lifter
        # writes C++ by default, but --single-file writes ppu_recomp.c, and a
        # port that took it would not compile without this. The runtime's own
        # build already carries the same flag for the same reason.
        /experimental:c11atomics
    )
    target_compile_definitions(${PROJECT_NAME} PRIVATE
        _CRT_SECURE_NO_WARNINGS
    )
endif()

# The lifted translation units are machine-generated and can run to hundreds of
# thousands of lines each, so they get their own flags:
#
#   - warnings off. They are about generated code and nobody will act on them,
#     and at this volume they bury the diagnostics that matter.
#   - no floating-point contraction. arm64 fuses a multiply and an add by
#     default; a PPC fmadd is spelt as one where the lifter means one.
#   - /bigobj on MSVC. A single lifted file routinely passes the 65,536-section
#     limit of the default object format.
if(MSVC)
    set_source_files_properties(${RECOMP_SOURCES} PROPERTIES
        COMPILE_OPTIONS "/w;/bigobj")
else()
    set_source_files_properties(${RECOMP_SOURCES} PROPERTIES
        COMPILE_OPTIONS "-w;-ffp-contract=off")
    # Guest loads and stores inline instead of one call each (see the header).
    # SSE4.1 is already the floor of the SPU sources; here it inlines the
    # rounding in the float-to-integer conversions.
    set_property(SOURCE ${RECOMP_SOURCES} APPEND PROPERTY COMPILE_OPTIONS
        -include "${CMAKE_CURRENT_SOURCE_DIR}/ppu_inline_memory.h")
    set_property(SOURCE ${RECOMP_SOURCES} APPEND PROPERTY OBJECT_DEPENDS
        "${CMAKE_CURRENT_SOURCE_DIR}/ppu_inline_memory.h")
    if(CMAKE_SYSTEM_PROCESSOR MATCHES "^(AMD64|amd64|x86_64)$")
        set_property(SOURCE ${RECOMP_SOURCES} APPEND PROPERTY COMPILE_OPTIONS -msse4.1)
    endif()
endif()
# The GCM control block address (ppu_hle_inject_base, cellGcmSys.c). The inline
# 32-bit accessors compare against it, and the runtime keeps them switched off
# when the two disagree.
target_compile_definitions(${PROJECT_NAME} PRIVATE PPU_INJECT_BASE_C=0x20000000u)

# ---------------------------------------------------------------------------
# Install
# ---------------------------------------------------------------------------
install(TARGETS ${PROJECT_NAME} RUNTIME DESTINATION bin)
