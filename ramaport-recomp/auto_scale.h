#pragma once

/* Render scale (1 = the PS3's 720p, at most 3) for a display height and a GPU. */
double ramaport_scale_for(int height, unsigned long long vram_mb, bool shared_memory);
/* The same for the GPU the renderer will use (D3D12_ADAPTER, else the fastest). */
double ramaport_auto_scale(int height);
