/*
 * rsx_post_aa.c -- anti-aliasing and light sharpening of the finished frame for the D3D12 backend.
 *
 * One full-screen pass that also puts the frame on the back buffer, before the port's own overlay is drawn. Drawing
 * it there replaces a copy to the back buffer and a copy back out of it (a GPU hang on an RX 5600 XT stopped at the
 * first of the two, RamaPort #6):
 *  - a pixel on an edge gets FXAA-style anti-aliasing, written from the published idea (T. Lottes): find the
 *    direction of the edge, search along it for its ends and move the sample towards the other side of the edge;
 *  - every other pixel gets contrast-limited sharpening from the four neighbours the edge test has already read.
 *    It fades out towards the edge threshold, so it never brings back the edges the first part softened.
 *
 * RAMAPORT_AA=1 and RAMAPORT_SHARPEN=<0..100> turn the parts on (the launcher sets both); with neither the picture is
 * drawn as the game made it. If the pass cannot be created, the frame is copied and shown unfiltered.
 */
#ifdef _WIN32
#ifndef WIN32_LEAN_AND_MEAN
#define WIN32_LEAN_AND_MEAN
#endif
#include <windows.h>
#include <d3d12.h>
#include <d3dcompiler.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include "rsx_d3d12_abi.h"
#include "rsx_post_aa.h"

static const char s_vs[] =
    "float4 main(uint i : SV_VertexID) : SV_Position {\n"
    "  return float4(i == 1 ? 3.0 : -1.0, i == 2 ? -3.0 : 1.0, 0.0, 1.0);\n"
    "}\n";

static const char s_ps[] =
    "Texture2D<float4> src : register(t0);\n"
    "SamplerState smp : register(s0);\n"
    "cbuffer c : register(b0) { float2 px; float aa; float sharpen; };\n"
    "static const float THRESHOLD = 0.125, THRESHOLD_MIN = 0.0312, SUBPIXEL = 0.5;\n"
    "static const float STEPS[10] = { 1.0, 1.0, 1.0, 1.0, 1.5, 2.0, 2.0, 2.0, 4.0, 8.0 };\n"
    "float luma(float3 c) { return dot(c, float3(0.299, 0.587, 0.114)); }\n"
    "float3 at(float2 uv) { return src.SampleLevel(smp, uv, 0).rgb; }\n"
    "float4 main(float4 pos : SV_Position) : SV_Target {\n"
    "  if (aa == 0.0 && sharpen == 0.0) return src.Load(int3(pos.xy, 0));\n"
    "  float2 uv = pos.xy * px;\n"
    "  float4 center = src.SampleLevel(smp, uv, 0);\n"
    "  float3 m = center.rgb;\n"
    "  float3 n = src.SampleLevel(smp, uv, 0, int2(0, -1)).rgb, s = src.SampleLevel(smp, uv, 0, int2(0, 1)).rgb;\n"
    "  float3 w = src.SampleLevel(smp, uv, 0, int2(-1, 0)).rgb, e = src.SampleLevel(smp, uv, 0, int2(1, 0)).rgb;\n"
    "  float lm = luma(m), ln = luma(n), ls = luma(s), lw = luma(w), le = luma(e);\n"
    "  float hi = max(lm, max(max(ln, ls), max(lw, le))), lo = min(lm, min(min(ln, ls), min(lw, le)));\n"
    "  float range = hi - lo, limit = max(THRESHOLD_MIN, hi * THRESHOLD);\n"
    "  if (aa == 0.0 || range < limit) {\n"
    "    if (sharpen == 0.0) return center;\n"
    /* as AMD's CAS: the closer the neighbourhood is to black or white, the less room there is */
    "    float3 mn = min(m, min(min(n, s), min(w, e))), mx = max(m, max(max(n, s), max(w, e)));\n"
    "    float3 room = sqrt(saturate(min(mn, 1.0 - mx) / max(mx, 1e-4)));\n"
    "    float3 k = -room * lerp(0.0, 0.2, sharpen) * (aa == 0.0 ? 1.0 : saturate(2.0 - 2.0 * range / limit));\n"
    "    return float4(saturate((m + (n + s + w + e) * k) / (1.0 + 4.0 * k)), center.a);\n"
    "  }\n"
    "  float lnw = luma(src.SampleLevel(smp, uv, 0, int2(-1, -1)).rgb), lne = luma(src.SampleLevel(smp, uv, 0, int2(1, -1)).rgb);\n"
    "  float lsw = luma(src.SampleLevel(smp, uv, 0, int2(-1, 1)).rgb), lse = luma(src.SampleLevel(smp, uv, 0, int2(1, 1)).rgb);\n"
    /* the second derivative is large across the edge and small along it */
    "  float eh = 2.0 * abs(ln + ls - 2.0 * lm) + abs(lne + lse - 2.0 * le) + abs(lnw + lsw - 2.0 * lw);\n"
    "  float ev = 2.0 * abs(lw + le - 2.0 * lm) + abs(lne + lnw - 2.0 * ln) + abs(lse + lsw - 2.0 * ls);\n"
    "  bool horizontal = eh >= ev;\n"
    "  float la = horizontal ? ln : lw, lb = horizontal ? ls : le;\n"
    "  bool to_b = abs(lb - lm) >= abs(la - lm);\n"
    "  float across = to_b ? lb : la, gradient = abs(across - lm);\n"
    "  float2 normal = (horizontal ? float2(0.0, px.y) : float2(px.x, 0.0)) * (to_b ? 1.0 : -1.0);\n"
    "  float2 along = horizontal ? float2(px.x, 0.0) : float2(0.0, px.y);\n"
    "  float ledge = 0.5 * (across + lm), stop = 0.25 * gradient;\n"
    "  float2 up = uv + 0.5 * normal + along, un = uv + 0.5 * normal - along;\n"
    "  float ep = luma(at(up)) - ledge, en = luma(at(un)) - ledge;\n"
    "  bool dp = abs(ep) >= stop, dn = abs(en) >= stop;\n"
    "  [loop] for (int i = 0; i < 10 && !(dp && dn); i++) {\n"
    "    if (!dp) { up += along * STEPS[i]; ep = luma(at(up)) - ledge; dp = abs(ep) >= stop; }\n"
    "    if (!dn) { un -= along * STEPS[i]; en = luma(at(un)) - ledge; dn = abs(en) >= stop; }\n"
    "  }\n"
    "  float2 fp = up - uv, fn = uv - un;\n"
    "  float distp = horizontal ? fp.x : fp.y, distn = horizontal ? fn.x : fn.y;\n"
    /* the end only counts when the luma there moves the same way as this pixel does */
    "  bool good = ((distp < distn ? ep : en) < 0.0) != (lm < ledge);\n"
    "  float offset = good ? 0.5 - min(distp, distn) / (distp + distn) : 0.0;\n"
    "  float avg = (2.0 * (ln + ls + lw + le) + lnw + lne + lsw + lse) / 12.0;\n"
    "  float sub = smoothstep(0.0, 1.0, saturate(abs(avg - lm) / range));\n"
    "  offset = max(offset, sub * sub * SUBPIXEL);\n"
    "  return float4(at(uv + normal * offset), center.a);\n"
    "}\n";

#define SRV_SLOTS 8u   /* more than the frames that can be in flight; slot 0 is s_copy */
static ID3D12RootSignature*  s_root;
static ID3D12PipelineState*  s_pso;
static ID3D12DescriptorHeap* s_heap;
static UINT                  s_inc;
static ID3D12Resource*       s_copy;      /* the in-place pass's source; PIXEL_SHADER_RESOURCE between frames */
static unsigned              s_w, s_h;
static int                   s_aa, s_sharpen;
static int                   s_pass, s_inplace;   /* 0 untried, 1 ready, -1 failed */

static int fail(const char* what, HRESULT hr)
{
    fprintf(stderr, "[POSTAA] %s failed (0x%08lX): the picture is shown unfiltered\n", what, (unsigned long)hr);
    return -1;
}

static HRESULT compile(const char* src, size_t len, const char* target, ID3DBlob** out)
{
    ID3DBlob* err = NULL;
    HRESULT hr = D3DCompile(src, len, "post_aa", NULL, NULL, "main", target, D3DCOMPILE_OPTIMIZATION_LEVEL3, 0, out, &err);
    if (err) {
        if (FAILED(hr)) fprintf(stderr, "[POSTAA] %s\n", (const char*)err->lpVtbl->GetBufferPointer(err));
        err->lpVtbl->Release(err);
    }
    return hr;
}

static int create_pipeline(ID3D12Device* dev)
{
    D3D12_DESCRIPTOR_RANGE range = {0};
    range.RangeType = D3D12_DESCRIPTOR_RANGE_TYPE_SRV;
    range.NumDescriptors = 1;
    D3D12_ROOT_PARAMETER rp[2];
    memset(rp, 0, sizeof rp);
    rp[0].ParameterType = D3D12_ROOT_PARAMETER_TYPE_32BIT_CONSTANTS;
    rp[0].Constants.Num32BitValues = 4;
    rp[0].ShaderVisibility = D3D12_SHADER_VISIBILITY_PIXEL;
    rp[1].ParameterType = D3D12_ROOT_PARAMETER_TYPE_DESCRIPTOR_TABLE;
    rp[1].DescriptorTable.NumDescriptorRanges = 1;
    rp[1].DescriptorTable.pDescriptorRanges = &range;
    rp[1].ShaderVisibility = D3D12_SHADER_VISIBILITY_PIXEL;
    D3D12_STATIC_SAMPLER_DESC sd = {0};
    sd.Filter = D3D12_FILTER_MIN_MAG_LINEAR_MIP_POINT;
    sd.AddressU = sd.AddressV = sd.AddressW = D3D12_TEXTURE_ADDRESS_MODE_CLAMP;
    sd.MaxAnisotropy = 1;
    sd.ComparisonFunc = D3D12_COMPARISON_FUNC_NEVER;
    sd.ShaderVisibility = D3D12_SHADER_VISIBILITY_PIXEL;
    D3D12_ROOT_SIGNATURE_DESC rd = {0};
    rd.NumParameters = 2; rd.pParameters = rp;
    rd.NumStaticSamplers = 1; rd.pStaticSamplers = &sd;
    ID3DBlob *sig = NULL, *err = NULL, *vb = NULL, *pb = NULL;
    HRESULT hr = D3D12SerializeRootSignature(&rd, D3D_ROOT_SIGNATURE_VERSION_1, &sig, &err);
    if (err) err->lpVtbl->Release(err);
    if (SUCCEEDED(hr)) {
        hr = dev->lpVtbl->CreateRootSignature(dev, 0, sig->lpVtbl->GetBufferPointer(sig), sig->lpVtbl->GetBufferSize(sig),
                                              &IID_ID3D12RootSignature, (void**)&s_root);
        sig->lpVtbl->Release(sig);
    }
    if (FAILED(hr)) return fail("root signature", hr);
    hr = compile(s_vs, sizeof s_vs - 1, "vs_5_0", &vb);
    if (SUCCEEDED(hr)) hr = compile(s_ps, sizeof s_ps - 1, "ps_5_0", &pb);
    if (SUCCEEDED(hr)) {
        D3D12_GRAPHICS_PIPELINE_STATE_DESC pd;
        memset(&pd, 0, sizeof pd);
        pd.pRootSignature = s_root;
        pd.VS.pShaderBytecode = vb->lpVtbl->GetBufferPointer(vb); pd.VS.BytecodeLength = vb->lpVtbl->GetBufferSize(vb);
        pd.PS.pShaderBytecode = pb->lpVtbl->GetBufferPointer(pb); pd.PS.BytecodeLength = pb->lpVtbl->GetBufferSize(pb);
        pd.BlendState.RenderTarget[0].RenderTargetWriteMask = D3D12_COLOR_WRITE_ENABLE_ALL;
        pd.RasterizerState.FillMode = D3D12_FILL_MODE_SOLID;
        pd.RasterizerState.CullMode = D3D12_CULL_MODE_NONE;
        pd.SampleMask = 0xFFFFFFFFu;
        pd.PrimitiveTopologyType = D3D12_PRIMITIVE_TOPOLOGY_TYPE_TRIANGLE;
        pd.NumRenderTargets = 1;
        pd.RTVFormats[0] = DXGI_FORMAT_R8G8B8A8_UNORM;
        pd.SampleDesc.Count = 1;
        hr = dev->lpVtbl->CreateGraphicsPipelineState(dev, &pd, &IID_ID3D12PipelineState, (void**)&s_pso);
    }
    if (vb) vb->lpVtbl->Release(vb);
    if (pb) pb->lpVtbl->Release(pb);
    return FAILED(hr) ? fail("pipeline", hr) : 1;
}

static int create_heap(ID3D12Device* dev)
{
    D3D12_DESCRIPTOR_HEAP_DESC hd = {0};
    hd.Type = D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV;
    hd.NumDescriptors = SRV_SLOTS;
    hd.Flags = D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE;
    const HRESULT hr = dev->lpVtbl->CreateDescriptorHeap(dev, &hd, &IID_ID3D12DescriptorHeap, (void**)&s_heap);
    if (FAILED(hr)) return fail("descriptor heap", hr);
    s_inc = dev->lpVtbl->GetDescriptorHandleIncrementSize(dev, D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV);
    return 1;
}

static void write_srv(ID3D12Device* dev, ID3D12Resource* res, unsigned slot)
{
    D3D12_CPU_DESCRIPTOR_HANDLE ch;
    RSX_D3D12_CPU_HEAP_START(s_heap)(s_heap, &ch);
    ch.ptr += (SIZE_T)slot * s_inc;
    dev->lpVtbl->CreateShaderResourceView(dev, res, NULL, ch);
}

/* The back buffer never changes size while the game runs, so the copy is made once. */
static int create_copy(ID3D12Device* dev, unsigned w, unsigned h)
{
    D3D12_HEAP_PROPERTIES hp = {0};
    hp.Type = D3D12_HEAP_TYPE_DEFAULT;
    D3D12_RESOURCE_DESC td = {0};
    td.Dimension = D3D12_RESOURCE_DIMENSION_TEXTURE2D;
    td.Width = w; td.Height = h; td.DepthOrArraySize = 1; td.MipLevels = 1;
    td.Format = DXGI_FORMAT_R8G8B8A8_UNORM; td.SampleDesc.Count = 1;
    HRESULT hr = dev->lpVtbl->CreateCommittedResource(dev, &hp, D3D12_HEAP_FLAG_NONE, &td,
                                                      D3D12_RESOURCE_STATE_PIXEL_SHADER_RESOURCE, NULL,
                                                      &IID_ID3D12Resource, (void**)&s_copy);
    if (FAILED(hr)) return fail("frame copy", hr);
    write_srv(dev, s_copy, 0);
    s_w = w; s_h = h;
    return 1;
}

static int env_percent(const char* name)
{
    const char* e = getenv(name);
    const int v = e ? atoi(e) : 0;
    return v < 0 ? 0 : v > 100 ? 100 : v;
}

static int pass_ready(ID3D12Device* dev, unsigned w, unsigned h)
{
    if (s_pass == 0) {
        s_aa = env_percent("RAMAPORT_AA") != 0;
        s_sharpen = env_percent("RAMAPORT_SHARPEN");
        s_pass = create_pipeline(dev) > 0 && create_heap(dev) > 0 ? 1 : -1;
        if (s_pass > 0)
            fprintf(stderr, "[POSTAA] anti-aliasing %s, sharpening %d%% (%ux%u)\n", s_aa ? "on" : "off", s_sharpen, w, h);
    }
    return s_pass > 0;
}

static void record_pass(ID3D12GraphicsCommandList* cl, unsigned slot, D3D12_CPU_DESCRIPTOR_HANDLE rtv,
                        unsigned w, unsigned h, int filter)
{
    const D3D12_VIEWPORT vp = { 0, 0, (float)w, (float)h, 0, 1 };
    const D3D12_RECT sc = { 0, 0, (LONG)w, (LONG)h };
    const float c[4] = { 1.0f / (float)w, 1.0f / (float)h, filter && s_aa ? 1.0f : 0.0f,
                         filter ? (float)s_sharpen / 100.0f : 0.0f };
    D3D12_GPU_DESCRIPTOR_HANDLE gh;
    RSX_D3D12_GPU_HEAP_START(s_heap)(s_heap, &gh);
    gh.ptr += (UINT64)slot * s_inc;
    cl->lpVtbl->OMSetRenderTargets(cl, 1, &rtv, FALSE, NULL);
    cl->lpVtbl->RSSetViewports(cl, 1, &vp);
    cl->lpVtbl->RSSetScissorRects(cl, 1, &sc);
    cl->lpVtbl->SetGraphicsRootSignature(cl, s_root);
    cl->lpVtbl->SetDescriptorHeaps(cl, 1, &s_heap);
    cl->lpVtbl->SetGraphicsRoot32BitConstants(cl, 0, 4, c, 0);
    cl->lpVtbl->SetGraphicsRootDescriptorTable(cl, 1, gh);
    cl->lpVtbl->SetPipelineState(cl, s_pso);
    cl->lpVtbl->IASetPrimitiveTopology(cl, D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
    cl->lpVtbl->DrawInstanced(cl, 3, 1, 0, 0);
}

int rsx_post_aa_draw(ID3D12Device* dev, ID3D12GraphicsCommandList* cl, ID3D12Resource* src,
                     D3D12_CPU_DESCRIPTOR_HANDLE rtv, unsigned w, unsigned h, int filter)
{
    static unsigned next = 0;
    if (!pass_ready(dev, w, h)) return 0;
    const unsigned slot = 1u + next++ % (SRV_SLOTS - 1u);
    write_srv(dev, src, slot);
    record_pass(cl, slot, rtv, w, h, filter);
    return 1;
}

int rsx_post_aa_render(ID3D12Device* dev, ID3D12GraphicsCommandList* cl, ID3D12Resource* backbuffer,
                       D3D12_CPU_DESCRIPTOR_HANDLE rtv, unsigned w, unsigned h)
{
    if (!pass_ready(dev, w, h) || (!s_aa && !s_sharpen)) return 0;
    if (s_inplace == 0) s_inplace = create_copy(dev, w, h);
    if (s_inplace < 0 || w != s_w || h != s_h) return 0;

    D3D12_RESOURCE_BARRIER b[2];
    memset(b, 0, sizeof b);
    b[0].Type = b[1].Type = D3D12_RESOURCE_BARRIER_TYPE_TRANSITION;
    b[0].Transition.Subresource = b[1].Transition.Subresource = D3D12_RESOURCE_BARRIER_ALL_SUBRESOURCES;
    b[0].Transition.pResource = backbuffer;
    b[0].Transition.StateBefore = D3D12_RESOURCE_STATE_RENDER_TARGET;
    b[0].Transition.StateAfter = D3D12_RESOURCE_STATE_COPY_SOURCE;
    b[1].Transition.pResource = s_copy;
    b[1].Transition.StateBefore = D3D12_RESOURCE_STATE_PIXEL_SHADER_RESOURCE;
    b[1].Transition.StateAfter = D3D12_RESOURCE_STATE_COPY_DEST;
    cl->lpVtbl->ResourceBarrier(cl, 2, b);
    cl->lpVtbl->CopyResource(cl, s_copy, backbuffer);
    b[0].Transition.StateBefore = D3D12_RESOURCE_STATE_COPY_SOURCE;
    b[0].Transition.StateAfter = D3D12_RESOURCE_STATE_RENDER_TARGET;
    b[1].Transition.StateBefore = D3D12_RESOURCE_STATE_COPY_DEST;
    b[1].Transition.StateAfter = D3D12_RESOURCE_STATE_PIXEL_SHADER_RESOURCE;
    cl->lpVtbl->ResourceBarrier(cl, 2, b);
    record_pass(cl, 0, rtv, w, h, 1);
    return 1;
}
#endif
