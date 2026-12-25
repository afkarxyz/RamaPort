/*
 * test_post_aa.c -- the frame drawn by rsx_post_aa_draw must equal the old copy + in-place filter, bit for bit.
 *
 *   clang -O2 -I.. test_post_aa.c ../rsx_post_aa.c -ld3d12 -ldxgi -ld3dcompiler -ldxguid -o test_post_aa
 *   RAMAPORT_AA=1 RAMAPORT_SHARPEN=50 test_post_aa <adapter index>
 */
#define COBJMACROS
#include <windows.h>
#include <initguid.h>
#include <d3d12.h>
#include <dxgi1_4.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include "../rsx_d3d12_abi.h"
#include "../rsx_post_aa.h"

#define CHECK(x) do { HRESULT hr_ = (x); if (FAILED(hr_)) { printf("%s: 0x%08lX\n", #x, (unsigned long)hr_); return 1; } } while (0)
enum { W = 1920, H = 1080, PITCH = W * 4 };
static ID3D12Device* dev;
static ID3D12GraphicsCommandList* cl;

static ID3D12Resource* make(D3D12_HEAP_TYPE heap, int texture, D3D12_RESOURCE_STATES state)
{
    D3D12_HEAP_PROPERTIES hp = { heap };
    D3D12_RESOURCE_DESC d = { 0 };
    d.Dimension = texture ? D3D12_RESOURCE_DIMENSION_TEXTURE2D : D3D12_RESOURCE_DIMENSION_BUFFER;
    d.Width = texture ? W : PITCH * H; d.Height = texture ? H : 1; d.DepthOrArraySize = 1; d.MipLevels = 1;
    d.SampleDesc.Count = 1;
    if (texture) { d.Format = DXGI_FORMAT_R8G8B8A8_UNORM; d.Flags = D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET; }
    else d.Layout = D3D12_TEXTURE_LAYOUT_ROW_MAJOR;
    ID3D12Resource* r = NULL;
    ID3D12Device_CreateCommittedResource(dev, &hp, D3D12_HEAP_FLAG_NONE, &d, state, NULL, &IID_ID3D12Resource, (void**)&r);
    return r;
}
static void barrier(ID3D12Resource* r, D3D12_RESOURCE_STATES from, D3D12_RESOURCE_STATES to)
{
    D3D12_RESOURCE_BARRIER b = { 0 };
    b.Transition.pResource = r; b.Transition.StateBefore = from; b.Transition.StateAfter = to;
    b.Transition.Subresource = D3D12_RESOURCE_BARRIER_ALL_SUBRESOURCES;
    ID3D12GraphicsCommandList_ResourceBarrier(cl, 1, &b);
}
static void copy(ID3D12Resource* dst, ID3D12Resource* src, int dst_buffer, int src_buffer)
{
    D3D12_TEXTURE_COPY_LOCATION l[2] = { { dst }, { src } };
    for (int i = 0; i < 2; i++) if (i ? src_buffer : dst_buffer) {
        l[i].Type = D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT;
        l[i].PlacedFootprint.Footprint.Format = DXGI_FORMAT_R8G8B8A8_UNORM;
        l[i].PlacedFootprint.Footprint.Width = W; l[i].PlacedFootprint.Footprint.Height = H;
        l[i].PlacedFootprint.Footprint.Depth = 1; l[i].PlacedFootprint.Footprint.RowPitch = PITCH;
    }
    ID3D12GraphicsCommandList_CopyTextureRegion(cl, &l[0], 0, 0, 0, &l[1], NULL);
}

int main(int argc, char** argv)
{
    IDXGIFactory4* factory; IDXGIAdapter1* adapter = NULL; DXGI_ADAPTER_DESC1 ad;
    CHECK(CreateDXGIFactory1(&IID_IDXGIFactory4, (void**)&factory));
    CHECK(IDXGIFactory4_EnumAdapters1(factory, argc > 1 ? (UINT)atoi(argv[1]) : 0, &adapter));
    IDXGIAdapter1_GetDesc1(adapter, &ad);
    CHECK(D3D12CreateDevice((IUnknown*)adapter, D3D_FEATURE_LEVEL_11_0, &IID_ID3D12Device, (void**)&dev));
    D3D12_COMMAND_QUEUE_DESC qd = { D3D12_COMMAND_LIST_TYPE_DIRECT };
    ID3D12CommandQueue* q; ID3D12CommandAllocator* al; ID3D12Fence* fence; ID3D12DescriptorHeap* heap;
    CHECK(ID3D12Device_CreateCommandQueue(dev, &qd, &IID_ID3D12CommandQueue, (void**)&q));
    CHECK(ID3D12Device_CreateCommandAllocator(dev, D3D12_COMMAND_LIST_TYPE_DIRECT, &IID_ID3D12CommandAllocator, (void**)&al));
    CHECK(ID3D12Device_CreateCommandList(dev, 0, D3D12_COMMAND_LIST_TYPE_DIRECT, al, NULL, &IID_ID3D12GraphicsCommandList, (void**)&cl));
    CHECK(ID3D12Device_CreateFence(dev, 0, D3D12_FENCE_FLAG_NONE, &IID_ID3D12Fence, (void**)&fence));
    D3D12_DESCRIPTOR_HEAP_DESC hd = { D3D12_DESCRIPTOR_HEAP_TYPE_RTV, 2 };
    CHECK(ID3D12Device_CreateDescriptorHeap(dev, &hd, &IID_ID3D12DescriptorHeap, (void**)&heap));

    ID3D12Resource* up = make(D3D12_HEAP_TYPE_UPLOAD, 0, D3D12_RESOURCE_STATE_GENERIC_READ);
    ID3D12Resource* src = make(D3D12_HEAP_TYPE_DEFAULT, 1, D3D12_RESOURCE_STATE_COPY_DEST);
    ID3D12Resource *out[2], *back[2];
    D3D12_CPU_DESCRIPTOR_HANDLE rtv[2];
    for (int i = 0; i < 2; i++) {
        out[i] = make(D3D12_HEAP_TYPE_DEFAULT, 1, i ? D3D12_RESOURCE_STATE_RENDER_TARGET : D3D12_RESOURCE_STATE_COPY_DEST);
        back[i] = make(D3D12_HEAP_TYPE_READBACK, 0, D3D12_RESOURCE_STATE_COPY_DEST);
        if (!up || !src || !out[i] || !back[i]) { printf("no memory\n"); return 1; }
        RSX_D3D12_CPU_HEAP_START(heap)(heap, &rtv[i]);
        rtv[i].ptr += (SIZE_T)i * ID3D12Device_GetDescriptorHandleIncrementSize(dev, D3D12_DESCRIPTOR_HEAP_TYPE_RTV);
        ID3D12Device_CreateRenderTargetView(dev, out[i], NULL, rtv[i]);
    }
    /* noise at the top, hard slanted edges in the middle, soft gradients below; alpha is noise everywhere */
    unsigned char* p; unsigned seed = 1;
    CHECK(ID3D12Resource_Map(up, 0, NULL, (void**)&p));
    for (int y = 0; y < H; y++) for (int x = 0; x < W; x++) for (int c = 0; c < 4; c++) {
        seed = seed * 1664525u + 1013904223u;
        const int v = y < H / 3 || c == 3 ? (int)(seed >> 24) : y < 2 * H / 3 ? ((x * 3 + y * (5 + c)) / 97 & 1) * 200 + 20 : (x + y * c) / 12;
        p[y * PITCH + x * 4 + c] = (unsigned char)v;
    }
    copy(src, up, 0, 1);
    barrier(src, D3D12_RESOURCE_STATE_COPY_DEST, D3D12_RESOURCE_STATE_COPY_SOURCE);
    copy(out[0], src, 0, 0);
    barrier(out[0], D3D12_RESOURCE_STATE_COPY_DEST, D3D12_RESOURCE_STATE_RENDER_TARGET);
    const int filtered = rsx_post_aa_render(dev, cl, out[0], rtv[0], W, H);
    barrier(src, D3D12_RESOURCE_STATE_COPY_SOURCE, D3D12_RESOURCE_STATE_PIXEL_SHADER_RESOURCE);
    if (!rsx_post_aa_draw(dev, cl, src, rtv[1], W, H, 1)) { printf("pass not created\n"); return 1; }
    for (int i = 0; i < 2; i++) {
        barrier(out[i], D3D12_RESOURCE_STATE_RENDER_TARGET, D3D12_RESOURCE_STATE_COPY_SOURCE);
        copy(back[i], out[i], 1, 0);
    }
    CHECK(ID3D12GraphicsCommandList_Close(cl));
    ID3D12CommandQueue_ExecuteCommandLists(q, 1, (ID3D12CommandList**)&cl);
    ID3D12CommandQueue_Signal(q, fence, 1);
    CHECK(ID3D12Fence_SetEventOnCompletion(fence, 1, NULL));
    CHECK(ID3D12Device_GetDeviceRemovedReason(dev));
    unsigned char* r[2]; int differ = 0, changed = 0;
    for (int i = 0; i < 2; i++) CHECK(ID3D12Resource_Map(back[i], 0, NULL, (void**)&r[i]));
    for (int i = 0; i < PITCH * H; i++) { differ += r[0][i] != r[1][i]; changed += r[1][i] != p[i]; }
    printf("%ls: filter %s, %d bytes changed by it, %d differ between the two paths\n", ad.Description, filtered ? "on" : "off", changed, differ);
    return differ || (!filtered && changed) || (filtered && !changed);
}
