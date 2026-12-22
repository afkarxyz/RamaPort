/* Inline guest memory access for the lifted PPU code.
 *
 * ppu_recomp.h, as the lifter wrote it, declares vm_read* / vm_write* as external functions, so every guest load and
 * store was a cross-module call: about 200,000 call sites, and roughly half of the main game thread's working time in
 * crowded races. CMake force-includes this header into the lifted translation units, which turns those names into the
 * plain access whenever the runtime says that is equivalent, and into the original call otherwise.
 *
 * The runtime (ppu_vm_gate_update in ppu_loader.cpp) publishes one limit per access kind. A limit of 0 sends every
 * access of that kind out of line; it is 0 until the first out-of-line access has picked the fast path, and stays 0
 * with any memory diagnostic switched on (PPU_INLINE_LOADS=0 also forces it). Always out of line:
 *   - stores to the null page and to a line an SPU has reserved,
 *   - 32-bit accesses in the raw-SPU register window (0xE0000000 up),
 *   - the GCM fence word (load) and FIFO put word (store), which have side effects.
 *
 * The accesses are volatile: guest threads and SPU jobs poll and publish through this memory, and the calls this
 * replaces kept the compiler from caching a load across a wait loop or reordering two stores. */
#pragma once
#include "ppu_recomp.h"

#ifndef PPU_INJECT_BASE_C
#error "PPU_INJECT_BASE_C must match ppu_hle_inject_base (set in CMakeLists.txt)"
#endif

#ifdef __cplusplus
extern "C" {
#endif
extern uint8_t* vm_base;
extern uint64_t g_ppu_ld_lim, g_ppu_st_lim2, g_ppu_ld32_lim, g_ppu_st32_lim2;
extern unsigned char s_coh_bitmap[];
#ifdef __cplusplus
}
#endif

typedef uint16_t ppu_mem16 __attribute__((aligned(1), may_alias));
typedef uint32_t ppu_mem32 __attribute__((aligned(1), may_alias));
typedef uint64_t ppu_mem64 __attribute__((aligned(1), may_alias));

#define PPU_LIKELY(x) __builtin_expect(!!(x), 1)

static inline int ppu_line_reserved(uint32_t ea)
{
    const uint32_t line = ea >> 7;
    return (*(const volatile unsigned char*)&s_coh_bitmap[line >> 3] >> (line & 7)) & 1;
}
/* A store that straddles two reservation lines goes out of line as well. */
static inline int ppu_store_inline(uint32_t ea, uint32_t size, uint64_t limit)
{
    return (uint64_t)(uint32_t)(ea - 0x1000u) + size <= limit && (ea & 127u) + size <= 128u && !ppu_line_reserved(ea);
}

static inline uint8_t ppu_load8(uint64_t a)
{
    const uint32_t ea = (uint32_t)a;
    if (PPU_LIKELY((uint64_t)ea + 1 <= g_ppu_ld_lim)) return *(const volatile uint8_t*)(vm_base + ea);
    return vm_read8(a);
}
static inline uint16_t ppu_load16(uint64_t a)
{
    const uint32_t ea = (uint32_t)a;
    if (PPU_LIKELY((uint64_t)ea + 2 <= g_ppu_ld_lim)) return __builtin_bswap16(*(const volatile ppu_mem16*)(vm_base + ea));
    return vm_read16(a);
}
static inline uint32_t ppu_load32(uint64_t a)
{
    const uint32_t ea = (uint32_t)a;
    if (PPU_LIKELY((uint64_t)ea + 4 <= g_ppu_ld32_lim && ea != PPU_INJECT_BASE_C + 0x2008u))
        return __builtin_bswap32(*(const volatile ppu_mem32*)(vm_base + ea));
    return vm_read32(a);
}
static inline uint64_t ppu_load64(uint64_t a)
{
    const uint32_t ea = (uint32_t)a;
    if (PPU_LIKELY((uint64_t)ea + 8 <= g_ppu_ld_lim)) return __builtin_bswap64(*(const volatile ppu_mem64*)(vm_base + ea));
    return vm_read64(a);
}
static inline void ppu_store8(uint64_t a, uint8_t v)
{
    const uint32_t ea = (uint32_t)a;
    if (PPU_LIKELY(ppu_store_inline(ea, 1, g_ppu_st_lim2))) *(volatile uint8_t*)(vm_base + ea) = v;
    else vm_write8(a, v);
}
static inline void ppu_store16(uint64_t a, uint16_t v)
{
    const uint32_t ea = (uint32_t)a;
    if (PPU_LIKELY(ppu_store_inline(ea, 2, g_ppu_st_lim2))) *(volatile ppu_mem16*)(vm_base + ea) = __builtin_bswap16(v);
    else vm_write16(a, v);
}
static inline void ppu_store32(uint64_t a, uint32_t v)
{
    const uint32_t ea = (uint32_t)a;
    if (PPU_LIKELY(ppu_store_inline(ea, 4, g_ppu_st32_lim2) && ea != PPU_INJECT_BASE_C + 0x2000u))
        *(volatile ppu_mem32*)(vm_base + ea) = __builtin_bswap32(v);
    else vm_write32(a, v);
}
static inline void ppu_store64(uint64_t a, uint64_t v)
{
    const uint32_t ea = (uint32_t)a;
    if (PPU_LIKELY(ppu_store_inline(ea, 8, g_ppu_st_lim2))) *(volatile ppu_mem64*)(vm_base + ea) = __builtin_bswap64(v);
    else vm_write64(a, v);
}

#define vm_read8(a)       ppu_load8(a)
#define vm_read16(a)      ppu_load16(a)
#define vm_read32(a)      ppu_load32(a)
#define vm_read64(a)      ppu_load64(a)
#define vm_write8(a, v)   ppu_store8(a, v)
#define vm_write16(a, v)  ppu_store16(a, v)
#define vm_write32(a, v)  ppu_store32(a, v)
#define vm_write64(a, v)  ppu_store64(a, v)
