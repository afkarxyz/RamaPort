/* rsx_xbox_glyphs.c -- Xbox pictures for the game's button prompts.
 *
 * Cars Race-O-Rama draws every prompt from one font texture, the same on the US and the European disc. When an Xbox
 * controller is in use, the upload of exactly that texture gets the cells of its buttons from xbox_glyphs.bin (drawn by
 * tools/make_xbox_glyphs.py). The disc files and guest memory stay as they are, so the prompts can change at any time. */
#include "rsx_xbox_glyphs.h"
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#ifdef _WIN32
#define strcasecmp _stricmp
#else
#include <strings.h>
#endif

#define ATLAS_BYTES (512u * 512u)              /* BC3: one byte per pixel */
#define ATLAS_ROW   (512u / 4u * 16u)          /* one row of 4x4 blocks */
#define ATLAS_FNV   0xC0AA11A2136F8B1EULL

#pragma clang diagnostic push
#pragma clang diagnostic ignored "-Wc23-extensions"
static const uint8_t k_glyphs[] = {
#embed "xbox_glyphs.bin"
};
#pragma clang diagnostic pop

extern volatile int g_pad_xbox;   /* cellPad.c: 1 Xbox controller, 0 another one, -1 none yet */

int rsx_xbox_glyphs_wanted(void)
{
    static int mode = -1;         /* 0 PlayStation, 1 Xbox, 2 auto */
    if (mode < 0) {
        const char* e = getenv("RAMAPORT_BUTTON_ICONS");
        mode = e && !strcasecmp(e, "xbox") ? 1 : e && !strcasecmp(e, "off") ? 0 : 2;
    }
    return mode == 2 ? g_pad_xbox == 1 : mode;
}

const uint8_t* rsx_xbox_glyphs_apply(const uint8_t* src, uint32_t bytes)
{
    static uint8_t atlas[ATLAS_BYTES];
    if (bytes != ATLAS_BYTES) return NULL;
    uint64_t h = 0xCBF29CE484222325ULL;
    for (uint32_t i = 0; i < bytes; i++) h = (h ^ src[i]) * 0x100000001B3ULL;
    if (h != ATLAS_FNV) return NULL;
    memcpy(atlas, src, bytes);
    const uint8_t* p = k_glyphs + 2;
    for (int n = k_glyphs[0] | k_glyphs[1] << 8; n > 0; n--) {
        uint16_t r[4];            /* x, y, width, height */
        memcpy(r, p, sizeof r); p += sizeof r;
        const size_t row = r[2] / 4u * 16u;
        for (uint32_t y = 0; y < r[3] / 4u; y++, p += row) memcpy(atlas + (r[1] / 4u + y) * ATLAS_ROW + r[0] / 4u * 16u, p, row);
    }
    fprintf(stderr, "[ramaport] button icons: Xbox\n");
    return atlas;
}
