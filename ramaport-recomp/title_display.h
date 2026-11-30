#pragma once
#include <cstdint>

float ramaport_horizontal_fov(float degrees);
float ramaport_aspect(float native_aspect);
float ramaport_inverse_aspect(float native_inverse);
int ramaport_frame_limit();
uint32_t ramaport_flip_reference(uint32_t guest_reference);
bool ramaport_pace_high_rate();
float ramaport_tick_delta(uint32_t elapsed_us, float original, float maximum);
