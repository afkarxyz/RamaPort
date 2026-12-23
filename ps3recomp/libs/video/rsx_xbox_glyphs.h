/* rsx_xbox_glyphs.h -- Xbox pictures for the game's button prompts (rsx_xbox_glyphs.c). */
#pragma once
#include <stdint.h>

/* The font texture the prompts are drawn from: 512x512 BC3, and its tex_csum_faces value. */
#define XBOX_GLYPHS_CSUM 0x35F0A1A5u

/* 1 = show Xbox buttons now: RAMAPORT_BUTTON_ICONS=xbox, or auto (the default) with an Xbox controller in use. */
int rsx_xbox_glyphs_wanted(void);

/* The font texture with its buttons replaced, or NULL when src is a different texture. Render thread only; the
 * result is valid until the next call. */
const uint8_t* rsx_xbox_glyphs_apply(const uint8_t* src, uint32_t bytes);
