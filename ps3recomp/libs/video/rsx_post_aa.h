/* rsx_post_aa.h -- anti-aliasing and sharpening of the finished frame (rsx_post_aa.c). */
#pragma once
#include <d3d12.h>

/* Draws the game's finished frame `src` (PIXEL_SHADER_RESOURCE state, w x h) onto the render target `rtv` of the same
 * size, with anti-aliasing and sharpening when `filter` is set and they are on, else unchanged. Changes the same
 * state as below. Returns 1 when drawn; 0 = nothing was recorded and the caller has to copy the frame. */
int rsx_post_aa_draw(ID3D12Device* dev, ID3D12GraphicsCommandList* cl, ID3D12Resource* src,
                     D3D12_CPU_DESCRIPTOR_HANDLE rtv, unsigned w, unsigned h, int filter);

/* Filters the back buffer in place, for a frame that rsx_post_aa_draw did not put there. It must be in RENDER_TARGET state and is left in it; the bound pipeline, root
 * signature, descriptor heaps, viewport and render target change. Returns 1 when the pass ran. */
int rsx_post_aa_render(ID3D12Device* dev, ID3D12GraphicsCommandList* cl, ID3D12Resource* backbuffer,
                       D3D12_CPU_DESCRIPTOR_HANDLE rtv, unsigned w, unsigned h);
