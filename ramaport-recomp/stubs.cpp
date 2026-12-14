/*
 * ps3recomp game project -- game-specific hooks and overrides.
 *
 * main.cpp is the runner and is game-agnostic. This file is where a port puts
 * everything that is not: the PRX loading hook it must answer, overrides for
 * firmware functions the HLE library gets wrong for this title, and patches
 * over recompiled code.
 *
 * It starts out as the empty version of all of that, which is what a game with
 * no lifted PRX and no overrides needs.
 */

#include <cstdio>
#include <cstdlib>
#include <cstring>
#ifdef _WIN32
#include <initguid.h>
#include <dxgi1_6.h>
#endif

#include "ppu_recomp.h"
#include "title_display.h"
#include "ps3emu/ps3types.h"
#include "ps3emu/error_codes.h"

extern "C" {
extern uint8_t* vm_base;
extern const char* ppu_vfs_root;
extern const char* g_ramaport_eboot_path;

typedef void (*hle_ctx_fn)(ppu_context*);
void ps3_hle_register_ctx(uint32_t nid, const char* name, hle_ctx_fn fn);

int ps3_stdout_immediate(void) { return 0; }
volatile int g_lodx_ab_set = 0;
void* spu_plug_lookup(void* ctx, uint32_t pc) {
    (void)ctx;
    (void)pc;
    return nullptr;
}
}

/* ---------------------------------------------------------------------------
 * CARS3.SPRX (Cars: Race-O-Rama Edge Geometry & Fragment Patch SPU jobs)
 *
 * CARS3.prx is a 61 KB PRX whose PH[0] (file off 0x100, size 0xE700) holds
 * 4 raw SPURS Job binaries, and whose 27-instruction module_start simply
 * writes those 4 (ea, size>>4) pairs into argp[0..7] and returns 0.
 * -----------------------------------------------------------------------*/
static constexpr uint32_t CARS3_PRX_BASE = 0x0D000000u;
static bool s_cars3_prx_loaded = false;

static bool load_cars3_prx_image(void)
{
    if (s_cars3_prx_loaded) return true;

    char candidates[4][1024];
    int ncand = 0;

    if (const char* env = getenv("PS3_CARS3_PRX"); env && *env) {
        snprintf(candidates[ncand++], sizeof(candidates[0]), "%s", env);
    }
    if (g_ramaport_eboot_path && *g_ramaport_eboot_path) {
        char dir[1024];
        snprintf(dir, sizeof(dir), "%s", g_ramaport_eboot_path);
        char* s1 = strrchr(dir, '/');
        char* s2 = strrchr(dir, '\\');
        char* sep = (s1 > s2) ? s1 : s2;
        if (sep) {
            *sep = '\0';
            snprintf(candidates[ncand++], sizeof(candidates[0]), "%s/CARS3.prx", dir);
            snprintf(candidates[ncand++], sizeof(candidates[0]), "%s/cars3.prx", dir);
        }
    }
    if (ppu_vfs_root && *ppu_vfs_root) {
        snprintf(candidates[ncand++], sizeof(candidates[0]), "%s/PS3_GAME/USRDIR/CARS3.prx", ppu_vfs_root);
    }

    FILE* f = nullptr;
    const char* used = nullptr;
    for (int i = 0; i < ncand; i++) {
        f = fopen(candidates[i], "rb");
        if (f) { used = candidates[i]; break; }
    }
    if (!f) {
        fprintf(stderr, "[ramaport] WARN: CARS3.prx not found (tried %d paths)\n", ncand);
        return false;
    }

    if (fseek(f, 0x100, SEEK_SET) != 0) { fclose(f); return false; }
    memset(vm_base + CARS3_PRX_BASE, 0, 0x10000); /* commit demand-paged VM region before fread */
    size_t got = fread(vm_base + CARS3_PRX_BASE, 1, 0xE700, f);
    fclose(f);
    if (got != 0xE700) {
        fprintf(stderr, "[ramaport] WARN: CARS3.prx short read (%zu/0xE700) from %s\n", got, used);
        return false;
    }

    s_cars3_prx_loaded = true;
    fprintf(stderr, "[ramaport] loaded CARS3.prx PH[0] (0xE700 bytes) at guest 0x%08X from %s\n",
            CARS3_PRX_BASE, used);
    return true;
}

static void hle_sys_prx_load_module(ppu_context* ctx)
{
    uint32_t path_ea = (uint32_t)ctx->gpr[3];
    const char* path = path_ea ? (const char*)(vm_base + path_ea) : "(null)";
    fprintf(stderr, "[ramaport] sys_prx_load_module(\"%s\")\n", path);
    if (path && (strstr(path, "cars3") || strstr(path, "CARS3"))) {
        if (load_cars3_prx_image()) {
            ctx->gpr[3] = 1; /* positive sys_prx_id_t */
            return;
        }
    }
    ctx->gpr[3] = 1;
}

static void hle_sys_prx_start_module(ppu_context* ctx)
{
    uint32_t id = (uint32_t)ctx->gpr[3];
    uint32_t args = (uint32_t)ctx->gpr[4];
    uint32_t argp = (uint32_t)ctx->gpr[5];
    uint32_t modres_ea = (uint32_t)ctx->gpr[6];
    fprintf(stderr, "[ramaport] sys_prx_start_module(id=%u, args=%u, argp=0x%08X, modres=0x%08X)\n",
            id, args, argp, modres_ea);
    if (id == 1 && s_cars3_prx_loaded && argp) {
        /* Exact reproduction of CARS3.prx module_start (27 instructions at PH[0]+0x00) */
        vm_write32(argp + 0x00, CARS3_PRX_BASE + 0x00000100u);
        vm_write32(argp + 0x04, (0x0000C500u + 15u) >> 4);
        vm_write32(argp + 0x08, CARS3_PRX_BASE + 0x0000D180u);
        vm_write32(argp + 0x0C, (0x00001520u + 15u) >> 4);
        vm_write32(argp + 0x10, (CARS3_PRX_BASE + 0x0000C900u) | 1u);
        vm_write32(argp + 0x14, (0x00000820u + 15u) >> 4);
        vm_write32(argp + 0x18, CARS3_PRX_BASE + 0x0000C680u);
        vm_write32(argp + 0x1C, (0x00000220u + 15u) >> 4);
    }
    if (modres_ea) vm_write32(modres_ea, 0);
    ctx->gpr[3] = 0; /* CELL_OK */
}

static void hle_sys_spu_printf_initialize(ppu_context* ctx)
{
    ctx->gpr[3] = 0; /* CELL_OK */
}

extern "C" {
void     ppu_register_function(uint64_t addr, void (*fn)(ppu_context*));
uint32_t cellGcmGetFlipStatus(void);
}

static void hle_ramaport_get_flip_status(ppu_context* ctx)
{
    if (ctx->lr == 0x00230AF0u && ramaport_frame_limit() == 60) {
        uint32_t self_ea = (uint32_t)ctx->gpr[30];
        if (self_ea >= 0x10000u && self_ea < 0xD0000000u && vm_read32(self_ea + 0x64) == 2u) {
            vm_write32(self_ea + 0x64, 1u);
        }
    }
    ctx->gpr[3] = cellGcmGetFlipStatus();
}

extern "C" void ps3_load_prx_modules(void)
{
    ps3_hle_register_ctx(0x26090058u, "sys_prx_load_module", hle_sys_prx_load_module);
    ps3_hle_register_ctx(0x9F18429Du, "sys_prx_start_module", hle_sys_prx_start_module);
    ps3_hle_register_ctx(0x45FE2FCEu, "_sys_spu_printf_initialize", hle_sys_spu_printf_initialize);
}

static void patch_stunt_mater_lua_dt_formats(void)
{
    /* Mater The Greater (Cars3ActivityStuntMater) passes frame dt to Lua via
     * four "%.02f" format strings in .rodata. Above 200 FPS (dt < 0.005s),
     * "%.02f" rounds dt to "0.00", zeroing Ramp Points, Landing Points, cursor
     * movement, and wind forces. Replace "%.02f)" (6 bytes) in-place with
     * "%.6f)\0" (6 bytes) so microsecond dt survives at any frame rate. */
    static const char* const kTargets[] = {
        "CurrentEnvironment.%s:UpdateCursorPosition(%.02f)",
        "CurrentEnvironment.%s:UpdateLandingPoints(%.02f)",
        "CurrentEnvironment.%s:UpdateWindForces(%.02f)",
        "CurrentEnvironment.%s:UpdateDrivingPoints(%.02f)",
    };
    constexpr uint32_t kScanStart = 0x00650000u;
    constexpr uint32_t kScanEnd   = 0x006B0000u;
    uint8_t* region = vm_base + kScanStart;
    const size_t region_len = kScanEnd - kScanStart;
    int patched = 0;

    for (const char* needle : kTargets) {
        const size_t nlen = strlen(needle);
        for (size_t off = 0; off + nlen <= region_len; ++off) {
            if (region[off] == (uint8_t)needle[0] && memcmp(region + off, needle, nlen) == 0) {
                /* Overwrite the trailing "%.02f)" (6 bytes) with "%.6f)\0". */
                memcpy(region + off + nlen - 6, "%.6f)", 6);
                ++patched;
                break;
            }
        }
    }
    fprintf(stderr, "[ramaport] patched %d/4 StuntMater Lua dt format strings (%%.02f -> %%.6f)\n",
            patched);
}

extern "C" void ramaport_post_hle_init(void)
{
    ps3_hle_register_ctx(0x72A577CEu, "cellGcmGetFlipStatus", hle_ramaport_get_flip_status);
    patch_stunt_mater_lua_dt_formats();
}

/* ---------------------------------------------------------------------------
 * Example: Override a specific NID
 *
 * The module system resolves function imports by NID.  To replace a default
 * HLE stub with custom logic, register your function at init time.
 * -----------------------------------------------------------------------*/

/*
 * Example: override cellGcmSetFlipMode (NID 0xA53D12AE) to force vsync.
 *
 *   static void my_cellGcmSetFlipMode(u32 mode)
 *   {
 *       printf("[hook] cellGcmSetFlipMode: forcing VSYNC (was %u)\n", mode);
 *       // Force vsync regardless of what the game requested
 *       cellGcmSetFlipMode(CELL_GCM_DISPLAY_VSYNC);
 *   }
 *
 * Then in your init code:
 *
 *   ps3::modules::override_nid(0xA53D12AE,
 *       reinterpret_cast<void*>(my_cellGcmSetFlipMode));
 */

/* ---------------------------------------------------------------------------
 * Example: Hook into module loading
 *
 * You can intercept cellSysmoduleLoadModule to perform custom actions
 * when a particular module is loaded.
 * -----------------------------------------------------------------------*/

/*
 *   static s32 my_loadmodule_hook(u16 id)
 *   {
 *       printf("[hook] Module 0x%04X loaded\n", id);
 *
 *       if (id == CELL_SYSMODULE_AUDIO) {
 *           // Perform custom audio backend initialization
 *           init_my_audio_backend();
 *       }
 *
 *       // Call the original implementation
 *       return cellSysmoduleLoadModule(id);
 *   }
 */

/* ---------------------------------------------------------------------------
 * Game-specific patches
 *
 * Sometimes you need to patch recompiled code at specific addresses.
 * Use the patch system to modify behavior without editing generated code.
 * -----------------------------------------------------------------------*/

/*
 *   // Skip an integrity check at guest address 0x00812FA0
 *   ps3::patches::nop_range(0x00812FA0, 0x00812FB0);
 *
 *   // Replace a function call with a direct return
 *   ps3::patches::force_return(0x009A1000, 0);  // return 0
 */
