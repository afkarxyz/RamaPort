/*
 * ps3recomp game project -- entry point template.
 *
 * This is the runner. It boots a lifted title through the toolkit's PPU
 * scaffold: allocate the flat guest VM, load the PPU ELF named on the command
 * line, register the lifted function table and the HLE NID handlers, start a
 * frame clock, and dispatch the entry OPD.
 *
 * The scaffold does the work; nothing below reimplements it. ppu_load_elf,
 * ppu_recomp_register, ppu_hle_init, ppu_sysprx_register, ppu_fs_register,
 * lv2_init_syscalls and ppu_run all come from the toolkit, compiled into this
 * project from PS3RECOMP_DIR (see CMakeLists.txt). What is left here is the
 * part a port owns: which backend to present through, how the frame clock is
 * paced, and whatever diagnostics the title turns out to need.
 *
 * runtime/ppu/tests/boot_main.cpp in the toolkit is the same boot in its
 * fully-instrumented form -- crash filter, hang watchdog, guest-PC sampling
 * profiler. Read it when a boot goes wrong; copy from it what the title
 * needs. It is deliberately not what a fresh project starts with.
 *
 * The one part that IS duplicated from it is the frame clock below, because a
 * port is expected to change its pacing and a shared one would be the wrong
 * shape for that. It was copied faithfully, comments and all. If a pacing bug
 * is fixed in one of the two, look at the other.
 *
 * This builds on Windows, macOS and Linux. CI builds and runs it against the
 * boot smoke title on the last two, and compile-checks it against clang-cl on
 * the first (tools/check_ppu_scaffold.py).
 */

/* The lifter's generated header, which declares ppu_context and the function
 * table. It comes first: everything below is written against that struct. */
#include "ppu_recomp.h"

/* The Win32 names -- Sleep, GetTickCount64, CreateThread, InterlockedIncrement,
 * VirtualAlloc, the scalar typedefs -- from one place. On Windows this is a
 * passthrough to <windows.h>; off Windows the toolkit's shim supplies the same
 * names over pthreads and mmap, so the call sites below are written once. */
#include "win32_compat.h"

#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#ifdef _WIN32
/* timeBeginPeriod: <windows.h> arrives with WIN32_LEAN_AND_MEAN set, which
 * excludes the multimedia timer API, so it is asked for by name -- and after
 * windows.h, since timeapi.h uses UINT. No shim exists off Windows because
 * there is nothing to shim: the 15.6 ms default timer granularity this works
 * around is a Windows problem. */
#include <timeapi.h>
#endif

/* ---------------------------------------------------------------------------
 * What the scaffold gives this file
 * -----------------------------------------------------------------------*/
extern "C" {
uint32_t ppu_load_elf(const char* path);      /* ELF -> guest RAM, returns entry OPD */
void     ppu_recomp_register(void);           /* generated: lifted table -> address map */
void     ppu_hle_init(void);                  /* firmware import NID -> HLE handler */
void     ppu_sysprx_register(void);           /* boot-critical CRT (sys_initialize_tls, ...) */
void     ppu_fs_register(void);               /* cellFs over the real game directory */
void     lv2_init_syscalls(void);             /* the lv2 syscall table */
int      ppu_run(uint32_t entry_opd, uint32_t stack_top);

/* This project's own: load whatever real system PRX modules the title needs
 * into guest RAM and register their exports. stubs.cpp has the empty version
 * a game with no lifted PRX wants. */
void     ps3_load_prx_modules(void);
void     ramaport_post_hle_init(void);

extern const char* ppu_vfs_root;              /* host dir the PS3 mount points map into */

/* The status the guest handed to sys_process_exit. A title that exits that way
 * never returns through ppu_run, so this is only read on the path where the
 * entry function unwound instead. */
extern int     g_sys_process_exit_called;
extern int32_t g_sys_process_exit_code;

/* Host-provided symbols the runtime and the HLE libraries link against. */
uint8_t* vm_base = nullptr;
extern uint32_t ppu_vm_size;                  /* ppu_loader.cpp: the OOB guard */

/* Guest-callback dispatch. g_ps3_guest_caller is the hook the HLE runtime
 * calls back into recompiled code through -- cellSysutil events and the GCM
 * vblank/flip handlers. ppu_guest_call does the OPD -> dispatch. */
typedef void (*ps3_guest_caller_fn)(uint32_t, uint64_t, uint64_t, uint64_t, uint64_t,
                                    uint64_t, uint64_t, uint64_t, uint64_t);
extern ps3_guest_caller_fn g_ps3_guest_caller;
uint64_t ppu_guest_call(uint32_t, uint64_t, uint64_t, uint64_t, uint64_t,
                        uint64_t, uint64_t, uint64_t, uint64_t);

/* The GCM half of the frame clock. */
void     cellGcmTickVBlank(void);
#ifdef _WIN32
void     cellGcm_fifo_kick_wait(unsigned ms);
#endif
int      cellGcm_fifo_has_work(void);
int      cellGcm_fifo_has_unblocked_work(void);
void     cellGcmTickFlip(void);
int      cellGcm_take_flip_pending(void);
void     cellGcm_rsx_process_fifo(void);      /* drain get -> put */
unsigned cellGcm_flip_request_count(void);
extern volatile int g_fifo_where;
}

/* ---------------------------------------------------------------------------
 * RSX present backend
 * -----------------------------------------------------------------------*/
/* D3D12 on Windows, Metal on Apple, and the null backend's headless software
 * path anywhere else -- the same selection runtime/host/host_posix.c and the
 * toolkit's boot harness make. All three expose the same three entry points,
 * so the frame clock below is backend-agnostic. */
#if defined(_WIN32)
extern "C" int  rsx_d3d12_backend_init(uint32_t w, uint32_t h, const char* title);
extern "C" void rsx_d3d12_backend_present(void);
extern "C" int  rsx_d3d12_backend_pump_messages(void);
#  define rsx_backend_init    rsx_d3d12_backend_init
#  define rsx_backend_present rsx_d3d12_backend_present
#  define rsx_backend_pump    rsx_d3d12_backend_pump_messages
#  define RSX_BACKEND_NAME    "D3D12"
#elif defined(__APPLE__)
extern "C" int  rsx_metal_backend_init(uint32_t w, uint32_t h, const char* title);
extern "C" void rsx_metal_backend_present(void);
extern "C" int  rsx_metal_backend_pump_messages(void);
#  define rsx_backend_init    rsx_metal_backend_init
#  define rsx_backend_present rsx_metal_backend_present
#  define rsx_backend_pump    rsx_metal_backend_pump_messages
#  define RSX_BACKEND_NAME    "Metal"
#else
extern "C" int  rsx_null_backend_init(uint32_t w, uint32_t h, const char* title);
extern "C" void rsx_null_backend_present(void);
extern "C" int  rsx_null_backend_pump_messages(void);
#  define rsx_backend_init    rsx_null_backend_init
#  define rsx_backend_present rsx_null_backend_present
#  define rsx_backend_pump    rsx_null_backend_pump_messages
#  define RSX_BACKEND_NAME    "null (headless software)"
#endif

/* ---------------------------------------------------------------------------
 * Configuration
 * -----------------------------------------------------------------------*/
/* The flat VM must span every region the PS3 memory map uses, not just the
 * game image: sys_ppu_thread_create puts thread stacks at 0xD0000000, so a
 * smaller arena makes every spawned thread's stack access out of bounds. */
#define VM_SIZE       0x100010000ull   /* the full 32-bit guest space + a 64K guard */
#define STACK_TOP     0x0FF00000u      /* main-thread stack, below the 0x10000000 segment */
#define WINDOW_WIDTH  1280
#define WINDOW_HEIGHT 720

/* ---------------------------------------------------------------------------
 * Frame clock
 * -----------------------------------------------------------------------*/
/* On real hardware the RSX raises a vblank interrupt about 60 times a second
 * and that is what drives the game's frame loop. With no RSX it is synthesized
 * here: a host thread calls cellGcmTickVBlank/TickFlip, which invoke the
 * handlers the guest registered, and drains the GCM FIFO. Without this the
 * title initialises, registers its handlers and then waits forever.
 *
 * The ticks are driven off real elapsed time rather than off how long present()
 * took. A hidden or occluded window makes present block hard, and pacing the
 * ticks behind it paces the whole game behind it. */
static volatile LONG g_frames_presented = 0;

/* Frames handed to the backend at a guest FLIP boundary -- one per frame the
 * guest actually finished. The presents made before the guest's first flip, so
 * a fresh window is not left blank through a long boot, carry no guest frame
 * and are deliberately not counted. */
extern "C" unsigned ppu_boot_frames_presented(void)
{
    return (unsigned)g_frames_presented;
}

static void present_guest_frame(void)
{
    rsx_backend_present();
    /* Signal flip completion once the completed guest frame batch has been
     * handed to the triple-buffered DXGI Flip-Model swapchain; the game's
     * explicit VBlank counter check (0x00230B90) still enforces exact 60/30 Hz
     * pacing without penalizing a 16.8 ms heavy scene with a 33.3 ms double-VBlank. */
    cellGcmTickFlip();
    /* This thread increments and guest threads read, so interlocked rather
     * than a volatile ++, which on arm64 is neither atomic nor a fence. */
    InterlockedIncrement(&g_frames_presented);
}

extern "C" {
const char* g_ramaport_eboot_path = nullptr;
void     ps3_freeze_dump_now(const char* reason);
void     ps3_dump_thread_stacks(const char* tag);
}

static DWORD WINAPI frame_clock(LPVOID)
{
    const char* title = getenv("PS3_TITLE");
    if (!title || !*title) title = "ps3recomp";

    int rsx_ok = (rsx_backend_init(WINDOW_WIDTH, WINDOW_HEIGHT, title) == 0);
    fprintf(stderr, "[rsx] %s backend init %s\n", RSX_BACKEND_NAME,
            rsx_ok ? "OK -- window open" : "FAILED");

    const char* fragments = getenv("GCM_FIFO_FRAGMENTS");
    const bool pending_for_every_flip = fragments && *fragments == '1';
    unsigned last_flip = 0;
    ULONGLONG start_tick = GetTickCount64();
#ifdef _WIN32
    LARGE_INTEGER qpc_freq, qpc_now;
    QueryPerformanceFrequency(&qpc_freq);
    QueryPerformanceCounter(&qpc_now);
    LONGLONG tick_step = qpc_freq.QuadPart / 60;
    LONGLONG next_qpc  = qpc_now.QuadPart;
#else
    ULONGLONG next_tick = start_tick;
#endif
    int boot_dump_done = (getenv("RAMAPORT_BOOT_DUMP") && atoi(getenv("RAMAPORT_BOOT_DUMP")) > 0) ? 0 : 2;

    for (;;) {
#ifdef _WIN32
        if (!cellGcm_fifo_has_unblocked_work()) {
            QueryPerformanceCounter(&qpc_now);
            LONGLONG rem_ticks = next_qpc - qpc_now.QuadPart;
            LONGLONG rem_us = (rem_ticks * 1000000LL) / qpc_freq.QuadPart;
            g_fifo_where = 1;
            if (rem_us > 2000) {
                if (cellGcm_fifo_has_work()) {
                    SwitchToThread();
                } else {
                    cellGcm_fifo_kick_wait(1);
                }
            } else if (rem_us > 0) {
                /* Precision wait across the final <= 2 ms before VBlank so Windows
                 * 1 ms timer ticks never delay 60.00 Hz VBlank delivery. */
                do {
                    if (cellGcm_fifo_has_unblocked_work()) break;
                    if (rem_us > 250) SwitchToThread();
                    else YieldProcessor();
                    QueryPerformanceCounter(&qpc_now);
                    rem_ticks = next_qpc - qpc_now.QuadPart;
                    rem_us = (rem_ticks * 1000000LL) / qpc_freq.QuadPart;
                } while (rem_ticks > 0);
            }
            g_fifo_where = 0;
        }
#else
        Sleep(1);
#endif
        ULONGLONG now = GetTickCount64();
        if (boot_dump_done == 0 && (now - start_tick) >= 4000) {
            boot_dump_done = 1;
            ps3_dump_thread_stacks("t4s");
        } else if (boot_dump_done == 1 && (now - start_tick) >= 6000) {
            boot_dump_done = 2;
            ps3_freeze_dump_now("boot_6s");
            ps3_dump_thread_stacks("t6s");
        }

        int fired = 0;
#ifdef _WIN32
        QueryPerformanceCounter(&qpc_now);
        while ((qpc_now.QuadPart - next_qpc) >= 0 && fired < 240) {
#else
        while ((long long)(now - next_tick) >= 0 && fired < 240) {
#endif
            cellGcmTickVBlank();
            cellGcmTickFlip();
            /* Present a pending flip BEFORE draining any further. The flip
             * fires at a get==put frame boundary on the guest thread, so the
             * batch held right now is exactly the completed frame; presenting
             * after the drain races the guest's next-frame writes and shows a
             * mixed one. */
            if (rsx_ok && cellGcm_take_flip_pending()) {
                g_fifo_where = 3;
                present_guest_frame();
                last_flip = cellGcm_flip_request_count();
            }
            /* Drain the FIFO every tick. This is what writes the RSX sync-fence
             * labels the game's per-frame logic blocks on, so it has to keep
             * advancing at 60 Hz even while present() throttles. */
            if (rsx_ok) {
                g_fifo_where = 2;
                cellGcm_rsx_process_fifo();
            }
#ifdef _WIN32
            next_qpc += tick_step;       /* exact 60.00 Hz */
#else
            next_tick += 16;             /* ~60 Hz */
#endif
            fired++;
        }
#ifdef _WIN32
        if (fired >= 4) {
            QueryPerformanceCounter(&qpc_now);
            if (qpc_now.QuadPart > next_qpc)
                next_qpc = qpc_now.QuadPart; /* resync cleanly after a loading/capture stall */
        }
#else
        if (fired >= 240) next_tick = now;               /* fell too far behind -- resync */
#endif

        /* Drain at the outer cadence too, not only on the 16 ms tick: titles
         * fence every render pass on a label the drain writes, and one wave of
         * those at 16 ms apiece paces the guest into single-figure frame rates.
         * Loop across flip boundaries so post-flip fences drain immediately. */
        if (rsx_ok) {
            for (int pass = 0; pass < 8; pass++) {
                if (cellGcm_take_flip_pending()) {
                    g_fifo_where = 3;
                    present_guest_frame();
                    last_flip = cellGcm_flip_request_count();
                }
                g_fifo_where = 2;
                cellGcm_rsx_process_fifo();

                int fp = cellGcm_take_flip_pending();
                unsigned fc = cellGcm_flip_request_count();
                if (fp || (!pending_for_every_flip && fc != last_flip)) {
                    g_fifo_where = 3;
                    present_guest_frame();
                    last_flip = fc;
                } else if (fc == 0 && pass == 0) {
                    g_fifo_where = 3;
                    rsx_backend_present();
                }
                if (!cellGcm_fifo_has_unblocked_work()) break;
            }
            g_fifo_where = 4;
            if (rsx_backend_pump() != 0) {
                /* The guest and audio mixer run independently of this frame clock. */
                exit(EXIT_SUCCESS);
            }
            g_fifo_where = 0;
        }
    }
    return 0;
}

/* ---------------------------------------------------------------------------
 * VFS root
 * -----------------------------------------------------------------------*/
/* Derive the directory holding PS3_GAME from the EBOOT path
 * <root>/PS3_GAME/USRDIR/EBOOT.elf -> <root>. $PS3_VFS_ROOT overrides. */
static char s_vfs_root[1024];

static void derive_vfs_root(const char* eboot)
{
    const char* env = getenv("PS3_VFS_ROOT");
    if (env && *env) { ppu_vfs_root = env; return; }

    strncpy(s_vfs_root, eboot, sizeof s_vfs_root - 1);
    for (char* p = s_vfs_root; *p; p++) if (*p == '\\') *p = '/';
    /* strip EBOOT.elf, USRDIR and PS3_GAME */
    for (int i = 0; i < 3; i++) { char* s = strrchr(s_vfs_root, '/'); if (s) *s = 0; }
    if (!s_vfs_root[0]) strcpy(s_vfs_root, ".");
    ppu_vfs_root = s_vfs_root;
}

/* ---------------------------------------------------------------------------
 * Guest VM
 * -----------------------------------------------------------------------*/
#ifdef _WIN32
#include <dbghelp.h>
static LONG WINAPI crash_filter(EXCEPTION_POINTERS* ep)
{
    DWORD code = ep->ExceptionRecord->ExceptionCode;
    ULONG_PTR addr = ep->ExceptionRecord->ExceptionInformation[1];
    ULONG_PTR rip = ep->ContextRecord->Rip;
    HMODULE mod = GetModuleHandleA(NULL);
    SymInitialize(GetCurrentProcess(), NULL, TRUE);
    char symbuf[sizeof(SYMBOL_INFO) + 256];
    SYMBOL_INFO* sym = (SYMBOL_INFO*)symbuf;
    sym->SizeOfStruct = sizeof(SYMBOL_INFO);
    sym->MaxNameLen = 255;
    DWORD64 disp = 0;
    const char* name = SymFromAddr(GetCurrentProcess(), rip, &disp, sym) ? sym->Name : "??";
    fprintf(stderr, "\n[CRASH] code=0x%08lX rip=0x%016llX (+0x%llX %s+0x%llX) fault=0x%016llX vm_base=%p\n",
            code, (unsigned long long)rip, (unsigned long long)(rip - (ULONG_PTR)mod),
            name, (unsigned long long)disp, (unsigned long long)addr, (void*)vm_base);
    void* bt[16];
    USHORT nbt = CaptureStackBackTrace(0, 16, bt, NULL);
    for (USHORT i = 0; i < nbt; i++) {
        DWORD64 bdisp = 0;
        const char* bname = SymFromAddr(GetCurrentProcess(), (DWORD64)bt[i], &bdisp, sym) ? sym->Name : "??";
        fprintf(stderr, "  #%02u 0x%016llX %s+0x%llX\n", i, (unsigned long long)bt[i], bname, (unsigned long long)bdisp);
    }
    fflush(stderr);
    return EXCEPTION_EXECUTE_HANDLER;
}

/* Demand-paging for the flat VM: reserve the whole 4 GB guest space, which
 * costs no commit, and commit each 64 KB page on first access. Every 32-bit
 * guest offset is then valid, so a garbage guest pointer reads zero instead of
 * killing the process. Faults outside the arena fall through untouched. */
static LONG WINAPI vm_commit_veh(EXCEPTION_POINTERS* ep)
{
    if (ep->ExceptionRecord->ExceptionCode == EXCEPTION_ACCESS_VIOLATION) {
        ULONG_PTR fault = ep->ExceptionRecord->ExceptionInformation[1];
        uintptr_t base  = (uintptr_t)vm_base;
        if (vm_base && fault >= base && fault < base + VM_SIZE) {
            void* page = (void*)(fault & ~(uintptr_t)0xFFFF);
            if (VirtualAlloc(page, 0x10000, MEM_COMMIT, PAGE_READWRITE))
                return EXCEPTION_CONTINUE_EXECUTION;
        }
    }
    return EXCEPTION_CONTINUE_SEARCH;
}
#endif

static bool alloc_guest_vm(void)
{
#ifdef _WIN32
    SetUnhandledExceptionFilter(crash_filter);
    AddVectoredExceptionHandler(1, vm_commit_veh);
    vm_base = (uint8_t*)VirtualAlloc(NULL, VM_SIZE, MEM_RESERVE, PAGE_READWRITE);
    ppu_vm_size = 0;              /* the whole space is backed; no OOB guard needed */
#else
    /* No vectored exception handlers off Windows, so the arena is committed up
     * front and lazily backed by the OS: only pages the title touches cost
     * anything. It stops below the 0xE0000000 mark, so ppu_vm_size arms the
     * loader's bounds check for what is left. */
    vm_base = (uint8_t*)calloc(1, 0xE0000000u);
    ppu_vm_size = 0xE0000000u;
#endif
    return vm_base != nullptr;
}

/* ---------------------------------------------------------------------------
 * Main
 * -----------------------------------------------------------------------*/
static void harness_guest_caller(uint32_t opd, uint64_t a0, uint64_t a1,
                                 uint64_t a2, uint64_t a3, uint64_t a4,
                                 uint64_t a5, uint64_t a6, uint64_t a7)
{
    ppu_guest_call(opd, a0, a1, a2, a3, a4, a5, a6, a7);
}

#ifdef _WIN32
static DWORD WINAPI watch_launcher_pipe(LPVOID pipe)
{
    char buffer[16];
    DWORD bytes_read;
    while (ReadFile(pipe, buffer, sizeof(buffer), &bytes_read, NULL) && bytes_read) {}
    exit(EXIT_SUCCESS);
}
#endif

int main(int argc, char** argv)
{
    if (argc < 2) {
        printf("usage: %s <PPU ELF>\n", argv[0]);
        return 2;
    }

#ifdef _WIN32
#pragma comment(lib, "winmm.lib")
    const char* watch_launcher = getenv("RAMAPORT_LAUNCHER_PIPE");
    if (watch_launcher && strcmp(watch_launcher, "1") == 0) {
        HANDLE pipe = GetStdHandle(STD_INPUT_HANDLE);
        if (GetFileType(pipe) == FILE_TYPE_PIPE) {
            HANDLE watcher = CreateThread(NULL, 0, watch_launcher_pipe, pipe, 0, NULL);
            if (!watcher) {
                fprintf(stderr, "[ramaport] cannot monitor launcher pipe (%lu)\n", GetLastError());
                return EXIT_FAILURE;
            }
            CloseHandle(watcher);
        }
    }
    /* 1 ms timer resolution. The default granularity is about 15.6 ms, which
     * inflates every shorter wait the title makes and throttles the whole
     * thing. POSIX timers are already fine-grained. */
    timeBeginPeriod(1);
    setvbuf(stdout, NULL, _IONBF, 0);   /* unbuffered: do not lose prints on a kill */
    /* Cars: Race-O-Rama calls cellGcmSetDefaultCommandBuffer() to switch back
     * from its temporary init context (0x00A0E62C, callback=NULL) to the default
     * recycling ring. Without repointing gCellGcmCurrentContext, the FIFO hits
     * end after ~20s of 3D rendering and stalls on a NULL callback. */
    if (!getenv("RAMAPORT_SKIP_INTRO"))
        _putenv("RAMAPORT_SKIP_INTRO=1");
    if (!getenv("GCM_DEFAULT_CTX_REPOINT"))
        _putenv("GCM_DEFAULT_CTX_REPOINT=1");
    /* Full-resolution GPU readback is a diagnostic, including on the 60 Hz path. */
    if (!getenv("BLACK_PROBE"))
        _putenv("BLACK_PROBE=0");
    if (!getenv("GCM_PREPARE_FIFO"))
        _putenv("GCM_PREPARE_FIFO=1");
    if (!getenv("RSX_ACCUM_FRAME"))
        _putenv("RSX_ACCUM_FRAME=1");
    if (!getenv("GCM_FIFO_FRAGMENTS"))
        _putenv("GCM_FIFO_FRAGMENTS=1");
    /* The game supplies its own camera constants, including negative c0.x. */
    if (!getenv("VP_NOFIXPROJ") && !getenv("VP_FIXPROJ"))
        _putenv("VP_NOFIXPROJ=1");
    if (!getenv("SPURS_APPEND_CHAIN"))
        _putenv("SPURS_APPEND_CHAIN=1");
    /* Disable inFamous-specific renderer workarounds that hijack 2-insn shaders
     * or scan 4 MB of guest heap every frame. */
    if (!getenv("LOD_SKY_ONLY"))
        _putenv("LOD_SKY_ONLY=0");
    if (!getenv("LOD_DIST_SCALE"))
        _putenv("LOD_DIST_SCALE=1");
    if (!getenv("CULL_VP_SCALE"))
        _putenv("CULL_VP_SCALE=0");
    /* Disable inFamous-specific WSOLA time-stretcher (AUDIO_STRETCH) and PLC mode-3
     * block-repeating, and give the audio mixer a deeper 75 ms buffer + 40 ms elastic
     * wait so late MultiStream SPU blocks arrive cleanly instead of garbling (#2). */
    if (!getenv("AUDIO_STRETCH"))
        _putenv("AUDIO_STRETCH=0");
    if (!getenv("AUDIO_PREPAD"))
        _putenv("AUDIO_PREPAD=14");
    if (!getenv("AUDIO_ELASTIC_US"))
        _putenv("AUDIO_ELASTIC_US=40000");
    if (!getenv("AUDIO_PLC_MODE"))
        _putenv("AUDIO_PLC_MODE=1");
    if (!getenv("GCM_REF_GAP_US"))
        _putenv("GCM_REF_GAP_US=10");
    if (!getenv("GCM_INDEX_SETUP"))
        _putenv("GCM_INDEX_SETUP=1");
    if (!getenv("GCM_STATE_PACKET"))
        _putenv("GCM_STATE_PACKET=1");
    if (!getenv("GCM_STATE_PACKET2"))
        _putenv("GCM_STATE_PACKET2=1");
    if (!getenv("TC_VEC"))
        _putenv("TC_VEC=1");
    if (!getenv("SPU_INTERP_UNLIFTED"))
        _putenv("SPU_INTERP_UNLIFTED=1");
    if (!getenv("PAD_KBM"))
        _putenv("PAD_KBM=0");
    if (!getenv("PS3_TITLE"))
        _putenv("PS3_TITLE=Cars: Race-O-Rama");
    if (!getenv("PS3_CLEAN_TITLE"))
        _putenv("PS3_CLEAN_TITLE=1");
    if (const char* vs = getenv("RAMAPORT_VSYNC")) {
        /* Flip-model DXGI swapchain with sync interval 0 (no ALLOW_TEARING) is already
         * 100% tear-free via DWM without blocking the D3D12 replay thread on a competing
         * 60 Hz clock against frame_clock's QPC VBlank timer. */
        if (!getenv("PRESENT_VSYNC"))
            _putenv("PRESENT_VSYNC=0");
        if (!getenv("PRESENT_TEARING"))
            _putenv((*vs == '0') ? "PRESENT_TEARING=1" : "PRESENT_TEARING=0");
    }
    if (!getenv("RES_SCALE")) {
        const char* rh = getenv("RAMAPORT_HEIGHT");
        const char* rw = getenv("RAMAPORT_WIDTH");
        int h = rh ? atoi(rh) : 0;
        if (h <= 0 && rw) h = (atoi(rw) * 9) / 16;
        if (h >= 2160)      _putenv("RES_SCALE=3.0");
        else if (h >= 1600) _putenv("RES_SCALE=2.2222");
        else if (h >= 1440) _putenv("RES_SCALE=2.0");
        else if (h >= 1080) _putenv("RES_SCALE=1.5");
        else if (h >= 900)  _putenv("RES_SCALE=1.25");
    }
#endif

    printf("=== ps3recomp game runner ===\n");

    if (!alloc_guest_vm()) {
        fprintf(stderr, "ERROR: could not allocate the guest address space\n");
        return 1;
    }

    g_ramaport_eboot_path = argv[1];
    uint32_t entry = ppu_load_elf(argv[1]);
    if (!entry) {
        fprintf(stderr, "ERROR: could not load %s\n", argv[1]);
        return 1;
    }

    derive_vfs_root(argv[1]);
    printf("[boot] VFS root: %s\n", ppu_vfs_root);

    ppu_recomp_register();   /* lifted function table -> address map */
    ps3_load_prx_modules();  /* this game's lifted system PRX, if it has any */
    ppu_hle_init();          /* firmware import NID -> HLE handlers */
    ramaport_post_hle_init();/* title-specific HLE hooks (e.g. 60 FPS unlock) */
    ppu_sysprx_register();   /* boot-critical CRT */
    ppu_fs_register();       /* cellFs over the game directory */
    lv2_init_syscalls();     /* the lv2 syscall table */

    /* Install the guest-callback hook, then start the frame clock. It no-ops
     * until the title registers its vblank and flip handlers during init. */
    g_ps3_guest_caller = harness_guest_caller;
    CreateThread(NULL, 4u * 1024 * 1024, frame_clock, NULL, 0, NULL);

    printf("\n[boot] dispatching entry OPD 0x%08X (stack top 0x%08X)\n\n",
           entry, STACK_TOP);

    int rc = ppu_run(entry, STACK_TOP);
    printf("\n[boot] ppu_run returned %d (entry function unwound)\n", rc);

    /* A title that called sys_process_exit never reaches this line: that path
     * ends in the host exit(). Getting here means the entry function returned
     * instead, so hand back the status the guest published if it published
     * one. Returning a hardcoded 0 would report success for a run that never
     * got anywhere. */
    return g_sys_process_exit_called ? (int)g_sys_process_exit_code : 0;
}
