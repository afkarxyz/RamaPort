"""Apply RamaPort camera and display overrides to the BLUS30319 PPU lift at build time."""
from pathlib import Path
import re
import sys


def function(source, name, edit):
    start = source.index(f"void func_{name}(ppu_context* ctx) {{")
    end = source.index("\n}", start)
    return source[:start] + edit(source[start:end]) + source[end:]


def camera_read(body, reg, field, count, transform):
    # Transform only camera geometry inputs. The stored gameplay FOV and aspect
    # remain in authored units for interpolation, scripts and getters.
    pattern = (rf"(vm_read32\(ctx->gpr\[{reg}\] \+ 0x{field}\); float ftmp; "
               rf"memcpy\(&ftmp, &tmp, 4\); ctx->fpr\[\d+\] = )ftmp;")
    body, found = re.subn(pattern, rf"\g<1>{transform}(ftmp);", body)
    if found != count:
        raise ValueError(f"unexpected camera reads of r{reg}+0x{field}: {found}, expected {count}")
    return body


def flip(body):
    fence = "ctx->gpr[4] = vm_read32(ctx->gpr[30] + 0x68);"
    gate = "if ((!((ctx->cr >> 4) & 4))) goto loc_00230BD4;"
    if body.count(fence) != 1 or body.count(gate) != 1:
        raise ValueError("unrecognized title flip routine")
    body = body.replace(fence, "ctx->gpr[4] = ramaport_flip_reference(vm_read32(ctx->gpr[30] + 0x68));")
    return body.replace(gate, "if (ramaport_pace_high_rate() || !((ctx->cr >> 4) & 4)) goto loc_00230BD4;")


def simulation_clock(body):
    # The guest clamps elapsed time to [1/rate, 3/rate], which would give
    # every render at least 16.7 ms of simulation even at 120+ FPS.
    minimum = "ctx->fpr[0] = (ctx->fpr[12] >= 0.0) ? ctx->fpr[13] : ctx->fpr[10];"
    if body.count(minimum) != 1:
        raise ValueError("unrecognized simulation timestep")
    return body.replace(minimum, minimum + "\n        ctx->fpr[0] = ramaport_tick_delta("
                        "static_cast<uint32_t>(ctx->gpr[7]), ctx->fpr[0], ctx->fpr[11]);")


source = Path(sys.argv[1]).read_text(encoding="utf-8")
for name, reg, fovs, aspect_field, aspects, aspect_fn in [
    ("002A2C18", 30, 3, "198", 2, "ramaport_inverse_aspect"),
    ("00458250", 6, 1, "198", 1, "ramaport_inverse_aspect"),
    ("0045F0A8", 23, 3, "17C", 3, "ramaport_aspect"),
]:
    if (name == "002A2C18") != (sys.argv[3] == "001"):
        continue
    source = function(source, name, lambda b: camera_read(
        camera_read(b, reg, "170", fovs, "ramaport_horizontal_fov"),
        reg, aspect_field, aspects, aspect_fn))
if sys.argv[3] == "001":
    source = function(source, "00230ABC", flip)
    source = function(source, "0032FFE8", simulation_clock)
Path(sys.argv[2]).write_text('#include "title_display.h"\n' + source, encoding="utf-8")
