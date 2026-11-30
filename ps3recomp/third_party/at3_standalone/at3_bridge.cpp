/* See at3_bridge.h. */
#include "at3_bridge.h"
#include "at3_decoders.h"

extern "C" void* at3p_open(int channels, int* block_align) { return atrac3p_alloc(channels, block_align); }
extern "C" void  at3p_close(void* dec) { atrac3p_free((ATRAC3PContext*)dec); }
extern "C" void  at3p_flush(void* dec) { atrac3p_flush_buffers((ATRAC3PContext*)dec); }
extern "C" int   at3p_decode(void* dec, float* left, float* right, int* samples,
                             const uint8_t* frame, int frame_bytes)
{
    float* out[2] = { left, right };
    return atrac3p_decode_frame((ATRAC3PContext*)dec, out, samples, frame, frame_bytes);
}

extern "C" void* at3_open(int channels, int block_align, int joint_stereo)
{
    if (channels < 1 || channels > 2 || block_align <= 0) return nullptr;
    uint8_t extra[14] = {0};
    extra[0] = 1; extra[1] = 0;
    uint32_t spf = (uint32_t)(1024 * channels);
    extra[2] = (uint8_t)(spf & 0xFFu);
    extra[3] = (uint8_t)((spf >> 8) & 0xFFu);
    extra[4] = (uint8_t)((spf >> 16) & 0xFFu);
    extra[5] = (uint8_t)((spf >> 24) & 0xFFu);
    uint8_t cm = (channels == 2 && joint_stereo) ? 1u : 0u;
    extra[6] = cm; extra[7] = 0;
    extra[8] = cm; extra[9] = 0;
    extra[10] = 1; extra[11] = 0;
    extra[12] = 0; extra[13] = 0;
    int ba = block_align;
    return atrac3_alloc(channels, &ba, extra, 14);
}

extern "C" void at3_close(void* dec)
{
    if (dec) atrac3_free((ATRAC3Context*)dec);
}

extern "C" void at3_flush(void* dec)
{
    if (dec) atrac3_flush_buffers((ATRAC3Context*)dec);
}

extern "C" int at3_decode(void* dec, float* left, float* right, int* samples,
                          const uint8_t* frame, int frame_bytes)
{
    if (!dec) return -1;
    float* out[2] = { left, right ? right : left };
    return atrac3_decode_frame((ATRAC3Context*)dec, out, samples, frame, frame_bytes);
}
