#include "title_display.h"
#include <chrono>
#include <cmath>
#include <algorithm>
#include <cstdlib>
#include <cstdio>
#include <cstring>
#include <thread>
#ifdef _WIN32
#define WIN32_LEAN_AND_MEAN
#define NOMINMAX
#include <windows.h>
#endif

namespace {
struct CameraScale {
    double width = 1.0;
    double fov = 1.0;
};

const CameraScale& camera() {
    static const CameraScale scales = [] {
        CameraScale cfg;
        const char* w = std::getenv("RAMAPORT_WIDTH");
        const char* h = std::getenv("RAMAPORT_HEIGHT");
        if (w && h && std::atoi(w) >= 640 && std::atoi(h) >= 480) {
            double aspect = double(std::atoi(w)) / std::atoi(h);
            if (aspect > 16.0 / 9.0 + 0.05) cfg.width = aspect / (16.0 / 9.0);
        }
        if (const char* f = std::getenv("RAMAPORT_FOV")) {
            double value = std::atof(f);
            if (value >= 0.70 && value <= 1.50) cfg.fov = value;
        }
        return cfg;
    }();
    return scales;
}

using Clock = std::chrono::steady_clock;

void wait_for_frame(Clock::time_point deadline) {
#ifdef _WIN32
    struct FrameTimer {
        HANDLE handle = CreateWaitableTimerExW(nullptr, nullptr, CREATE_WAITABLE_TIMER_HIGH_RESOLUTION,
                                               TIMER_MODIFY_STATE | SYNCHRONIZE);
        ~FrameTimer() { if (handle) CloseHandle(handle); }
    };
    static thread_local FrameTimer timer;
    auto ns = std::chrono::duration_cast<std::chrono::nanoseconds>(deadline - Clock::now()).count();
    if (ns <= 0) return;
    LARGE_INTEGER due;
    due.QuadPart = -(ns + 99) / 100;
    if (timer.handle && SetWaitableTimer(timer.handle, &due, 0, nullptr, nullptr, FALSE) &&
        WaitForSingleObject(timer.handle, INFINITE) == WAIT_OBJECT_0) return;
#endif
    std::this_thread::sleep_until(deadline);
}

}

float ramaport_horizontal_fov(float degrees) {
    const double scale = camera().width * camera().fov;
    if (scale == 1.0 || !(degrees > 0.0f && degrees < 180.0f)) return degrees;
    constexpr double half_angle = 3.14159265358979323846 / 360.0;
    return static_cast<float>(std::atan(std::tan(degrees * half_angle) * scale) / half_angle);
}

float ramaport_aspect(float native_aspect) {
    return static_cast<float>(native_aspect * camera().width);
}

float ramaport_inverse_aspect(float native_inverse) {
    return static_cast<float>(native_inverse / camera().width);
}

int ramaport_frame_limit() {
    static const int limit = [] {
        const char* rate = std::getenv("RAMAPORT_FPS");
        int fps = 60;
        if (rate && (std::strcmp(rate, "Unlimited") == 0 || std::strcmp(rate, "0") == 0)) fps = 0;
        else if (rate && std::atoi(rate) == 120) fps = 120;
        else if (rate && std::atoi(rate) == 30) fps = 30;
        std::fprintf(stderr, "[ramaport] render limit: %s (guest VBlank 60 Hz)\n",
                     fps == 0 ? "Unlimited" : fps == 120 ? "120 FPS" : fps == 30 ? "30 FPS" : "60 FPS");
        return fps;
    }();
    return limit;
}

uint32_t ramaport_flip_reference(uint32_t guest_reference) {
    int rate = ramaport_frame_limit();
    if (rate == 30 || rate == 60) return guest_reference;
    // At high rates two completed frames can fall within the same guest VBlank.
    // Give each FIFO fence its own tag so the second wait cannot see a stale match.
    static thread_local uint32_t sequence = 0x40000000u;
    return ++sequence;
}

bool ramaport_pace_high_rate() {
    const int rate = ramaport_frame_limit();
    if (rate == 0) return true;
    if (rate != 120) return false;
    static thread_local Clock::time_point deadline;
    const auto period = std::chrono::nanoseconds(1000000000 / rate);
    auto now = Clock::now();
    if (now < deadline) {
        wait_for_frame(deadline);
        deadline += period;
    } else {
        deadline = now + period;
    }
    return true;
}

float ramaport_tick_delta(uint32_t elapsed_us, float original, float maximum) {
    if (ramaport_frame_limit() == 30 || ramaport_frame_limit() == 60) return original;
    // Preserve the title's long-stall cap and eight-sample smoothing.
    return std::min(elapsed_us * 0.000001f, maximum);
}
