// auto_scale.cpp -- the internal resolution behind the launcher's "Auto".
//
// The game is light on the GPU (about 3 ms a frame at 3840x2160 on an RTX 4070 SUPER), so a graphics card with room
// to spare renders above the display resolution and the picture is scaled down: smoother edges and finer detail
// without costing frames. Everything else, and every GPU that shares the system's memory, gets the display's own size.
#include "auto_scale.h"
#include <algorithm>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#ifdef _WIN32
#define WIN32_LEAN_AND_MEAN
#define NOMINMAX
#include <windows.h>
#include <d3d12.h>
#include <dxgi1_6.h>
#endif

double ramaport_scale_for(int height, unsigned long long vram_mb, bool shared_memory) {
    if (height <= 0) return 1.0;
    const double display = height >= 900 ? height / 720.0 : 1.0;
    double extra = 1.0;
    if (!shared_memory) {
        if (vram_mb >= 11000) extra = 2.0;           // 12 GB cards (some report a little less): 4 samples a pixel
        else if (vram_mb >= 7000) extra = 4.0 / 3.0; // 8 GB cards
    }
    return std::min(3.0, display * extra);
}

double ramaport_auto_scale(int height) {
    unsigned long long vram_mb = 0;
    bool shared_memory = true;
#ifdef _WIN32
    // The same choice as the renderer: D3D12_ADAPTER counts hardware adapters, otherwise the fastest one.
    const char* chosen = std::getenv("D3D12_ADAPTER");
    const bool by_index = chosen && *chosen && _stricmp(chosen, "auto") != 0 && std::atoi(chosen) >= 0;
    IDXGIFactory6* factory = nullptr;
    if (SUCCEEDED(CreateDXGIFactory1(__uuidof(IDXGIFactory6), reinterpret_cast<void**>(&factory)))) {
        IDXGIAdapter1* adapter = nullptr;
        int hardware = 0;
        for (UINT i = 0; SUCCEEDED(by_index ? factory->EnumAdapters1(i, &adapter)
                                            : factory->EnumAdapterByGpuPreference(
                                                  i, DXGI_GPU_PREFERENCE_HIGH_PERFORMANCE, __uuidof(IDXGIAdapter1),
                                                  reinterpret_cast<void**>(&adapter)));
             ++i) {
            DXGI_ADAPTER_DESC1 desc{};
            adapter->GetDesc1(&desc);
            const bool usable = !(desc.Flags & DXGI_ADAPTER_FLAG_SOFTWARE);
            if (usable && (!by_index || hardware == std::atoi(chosen))) {
                vram_mb = desc.DedicatedVideoMemory >> 20;
                // Integrated graphics can report gigabytes as their own, so ask the driver.
                ID3D12Device* device = nullptr;
                if (vram_mb >= 7000 && SUCCEEDED(D3D12CreateDevice(adapter, D3D_FEATURE_LEVEL_11_0, __uuidof(ID3D12Device),
                                                                   reinterpret_cast<void**>(&device)))) {
                    D3D12_FEATURE_DATA_ARCHITECTURE arch{};
                    if (SUCCEEDED(device->CheckFeatureSupport(D3D12_FEATURE_ARCHITECTURE, &arch, sizeof arch)))
                        shared_memory = arch.UMA;
                    device->Release();
                }
                adapter->Release();
                break;
            }
            hardware += usable;
            adapter->Release();
        }
        factory->Release();
    }
#endif
    const double scale = ramaport_scale_for(height, vram_mb, shared_memory);
    std::fprintf(stderr, "[ramaport] auto resolution: display %dp, GPU memory %llu MB%s -> scale %.2f\n", height, vram_mb,
                 shared_memory ? " (shared or small)" : "", scale);
    return scale;
}
