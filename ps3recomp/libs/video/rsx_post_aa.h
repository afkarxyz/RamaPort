/* rsx_post_aa.h -- anti-aliasing and sharpening of the finished frame (rsx_post_aa.c). */
#pragma once
#include <d3d12.h>

/* Filters the back buffer in place. It must be in RENDER_TARGET state and is left in it; the bound pipeline, root
 * signature, descriptor heaps, viewport and render target change. Returns 1 when the pass ran. */
int rsx_post_aa_render(ID3D12Device* dev, ID3D12GraphicsCommandList* cl, ID3D12Resource* backbuffer,
                       D3D12_CPU_DESCRIPTOR_HANDLE rtv, unsigned w, unsigned h);
