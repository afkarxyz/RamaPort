/*
 * ps3recomp - cellFs VFS (sys_fs HLE)
 *
 * Backs the game's file I/O with the real host filesystem so it can load its
 * data/config/assets. Guest PS3 paths (/dev_bdvd/..., /app_home/..., /dev_hdd0,
 * etc.) are translated to a host root (the game directory that contains
 * PS3_GAME), set by the boot harness from the EBOOT path (or $PS3_VFS_ROOT).
 *
 * Only the calls the boot actually imports are implemented:
 *   cellFsOpen/Close/Read/Write/Lseek/Stat/Fstat/Opendir/Readdir/Closedir/
 *   Mkdir/Rmdir/Unlink/Fsync.
 *
 * Context-aware HLE: guest pointers (path, buffers, out params) are read/written
 * through vm_base in big-endian.
 */
#include "ppu_recomp.h"      /* ppu_context */
#include "../../libs/filesystem/edat.h"
#include "ps3emu/nid.h"      /* ps3_compute_nid */
#include "ps3emu/guest_call.h" /* ps3_invoke_guest: AIO completion is a guest OPD */
#include "sdata_decrypt.h"   /* SDATA/EDAT (NPD) decryption for cellFsSdataOpen */
#include "ps3emu/hz_stats.h"   /* v225A hitch attribution: guest file-read time */
#include <stdint.h>
#include <stdio.h>
#include <string.h>
#include <stdlib.h>
#include <sys/stat.h>
#include <thread>   /* v114 */
#include <chrono>
#include <string>
#include <vector>
#include <unordered_map>
#include <mutex>
#include <cctype>
#include "../platform/win32_dirent.h"   /* <dirent.h>, or a Win32 stand-in */

/* Guest-resolving host backtrace (ppu_loader.cpp). Must be declared at file scope:
 * `extern "C"` inside a function body is ill-formed in C++. */
extern "C" void ydkj_host_bt(const char* tag);
#include <fcntl.h>
#ifdef _WIN32
#include <io.h>          /* open/close on MinGW */
#else
#include <unistd.h>
#endif
#ifndef O_BINARY
#define O_BINARY 0       /* POSIX has no text/binary distinction */
#endif

extern "C" uint8_t* vm_base;
extern "C" void ppu_guest_caller(char* out, size_t n);
extern "C" uint32_t ppu_vm_size;
extern "C" void     ps3_hle_register_ctx(uint32_t nid, const char* name, void (*fn)(ppu_context*));
extern "C" void     vm_write32(uint64_t a, uint32_t v);
extern "C" void     vm_write64(uint64_t a, uint64_t v);
#include "../platform/win32_backtrace.h"   /* RtlCaptureStackBackTrace / GetModuleHandleA on POSIX */

/* Host root that the PS3 mount points map into (dir containing PS3_GAME). */
extern "C" const char* ppu_vfs_root = ".";

/* CELL_FS return / mode / flag constants. */
#define CELL_OK              0
#define CELL_FS_ENOENT       (-2147418106)   /* 0x80010006 -- was -2147418090, which is 0x80010016 = CELL_ENOTCONN, not ENOENT */
#define CELL_FS_EISDIR       (-2147418094)   /* 0x80010012 */
#define CELL_FS_EIO          (-2147418111)
#define CELL_FS_S_IFDIR      0x4000u
#define CELL_FS_S_IFREG      0x8000u
#define CELL_FS_O_RDONLY     0
#define CELL_FS_O_WRONLY     1
#define CELL_FS_O_RDWR       2
#define CELL_FS_O_CREAT      0x0200
#define CELL_FS_O_TRUNC      0x0400
#define CELL_FS_O_APPEND     0x0100
#define CELL_FS_SEEK_SET     0
#define CELL_FS_SEEK_CUR     1
#define CELL_FS_SEEK_END     2
#define CELL_FS_TYPE_DIR     1
#define CELL_FS_TYPE_REG     2

/* ---- guest memory string helpers ---- */
static void guest_strcpy(char* dst, uint32_t gaddr, size_t cap)
{
    size_t i = 0;
    for (; i < cap - 1; i++) {
        if (ppu_vm_size && gaddr + i >= ppu_vm_size) break;
        char c = (char)vm_base[gaddr + i];
        if (!c) break;
        dst[i] = c;
    }
    dst[i] = 0;
}

/* Defined in runtime/syscalls/sys_fs.c -- shared by all three path
 * translators. (extern "C" is ill-formed at block scope.) */
extern "C" void ps3_vfs_ps3game_fallback(char* path, size_t cap);

/* Translate a guest path to a host path under ppu_vfs_root. Known PS3 mount
 * prefixes are stripped; the rest is appended to the root. */
static void host_path(char* out, size_t cap, const char* guest)
{
    const char* rel = guest;
    /* /dev_hdd0 overlays the installed game-update dir (a disc title patched to
     * e.g. v1.30 runs the update's EBOOT and reads its patchN.farc from
     * /dev_hdd0/game/<title>/), mirroring the PS3/RPCS3 layout: base data on
     * /dev_bdvd (disc), update data on /dev_hdd0. Set PS3_HDD0_ROOT to the host
     * dir that /dev_hdd0 maps into (the one containing game/<title>/). */
    static const char* hdd0_root = nullptr; static int hdd0_init = 0;
    if (!hdd0_init) { hdd0_root = getenv("PS3_HDD0_ROOT"); hdd0_init = 1; }
    if (hdd0_root && strncmp(guest, "/dev_hdd0/", 10) == 0) {
        snprintf(out, cap, "%s/%s", hdd0_root, guest + 10);
        for (char* p = out; *p; p++) if (*p == '\\') *p = '/';
        return;
    }

    /* /dev_flash is FIRMWARE, not game data — mapping it into the game root (the
     * old behaviour) makes every firmware lookup miss. YDKJ's FMOD asks for
     * /dev_flash/sys/external/flashMP3.pic and, on a miss, prints "mp3 failed to
     * load MP3 codec (are you using the correct flash?)" and then crashes.
     * Serve it from a real dev_flash tree instead ($PS3_DEV_FLASH, else RPCS3's). */
    if (strncmp(guest, "/dev_flash/", 11) == 0) {
        const char* fw = getenv("PS3_DEV_FLASH");
        if (!fw || !*fw) fw = "D:/recomp/tools/rpcs3/dev_flash";
        snprintf(out, cap, "%s/%s", fw, guest + 11);
        for (char* p = out; *p; p++) if (*p == '\\') *p = '/';
        return;
    }

    static const char* mounts[] = {
        "/dev_bdvd/", "/app_home/", "/dev_hdd0/", "/dev_hdd1/",
        "/dev_flash/", "/host_root/", "/dev_usb000/", "/dev_usb/"
    };
    for (size_t i = 0; i < sizeof(mounts)/sizeof(mounts[0]); i++) {
        size_t n = strlen(mounts[i]);
        if (strncmp(guest, mounts[i], n) == 0) { rel = guest + n; break; }
        /* Every mount above ends in '/', so a BARE device root never matched
         * its own mount: "/dev_bdvd" is not a prefix-match for "/dev_bdvd/".
         * It fell through to the strip-leading-slash case and resolved to
         * <root>/dev_bdvd, which does not exist -- so a title that opendirs or
         * stats the device to check the medium is present reads it as "no
         * disc". YDKJ does exactly that, 27 times a boot, and consequently
         * loaded none of its Scaleform UI or FMOD banks: no logos, no legal
         * screen, just a clear colour.
         *
         * libs/filesystem/cellFs.c already carries this fix (Tokyo Jungle hit
         * the same wall and retried forever); ppu_fs is the other half of the
         * split filesystem and never got it. Map the bare root to the mount
         * directory itself. */
        if (n > 1 && strncmp(guest, mounts[i], n - 1) == 0 && guest[n - 1] == '\0') {
            rel = guest + n - 1;   /* points at the NUL -> <root>/ */
            break;
        }
    }
    if (rel == guest && guest[0] == '/') rel = guest + 1;   /* strip leading '/' */
    snprintf(out, cap, "%s/%s", ppu_vfs_root, rel);
    for (char* p = out; *p; p++) if (*p == '\\') *p = '/';
    ps3_vfs_ps3game_fallback(out, cap);
}

/* ---- fd / dir handle tables ---- */
#define FS_MAX 256
static FILE* g_files[FS_MAX];
static uint8_t g_fd_usm[FS_MAX];

/* ---- Direct ISO9660 streaming VFS ($PS3_ISO_PATH) ---- */
struct IsoExtent {
    uint64_t offset = 0;
    uint64_t size = 0;
};
struct IsoNode {
    std::string name;
    uint64_t offset = 0;
    uint64_t size = 0;
    bool is_dir = false;
    std::vector<IsoExtent> extents;
    std::vector<std::string> children;
};
struct IsoFd {
    bool active = false;
    uint64_t base_off = 0;
    uint64_t size = 0;
    uint64_t pos = 0;
    const std::vector<IsoExtent>* extents = nullptr;
};
struct IsoDirHandle {
    bool active = false;
    std::vector<std::pair<std::string, bool>> entries;
    size_t idx = 0;
};
static IsoFd g_iso_fd[FS_MAX];
static IsoDirHandle g_iso_dir[FS_MAX];

struct MemFd {
    bool active = false;
    const uint8_t* data = nullptr;
    uint64_t size = 0;
    uint64_t pos = 0;
};
static MemFd g_mem_fd[FS_MAX];

/* Minimal valid big-endian EM_SPU ELF for /dev_flash/sys/external/flashATRAC.pic when no firmware dump is installed.
 * MultiStream's PPU loader (cellMSATRACInit) parses the ELF section headers, DMAs the 128-byte payload to SPU LS,
 * calls the init entry ("MSAI" -> returns decode entry +0x10), and calls the decode entry ("MSAD" -> HLE ATRAC3). */
static const uint8_t* fs_lookup_synthetic_flash_file(const char* gpath, uint64_t* out_size)
{
    if (!gpath) return nullptr;
    if (strcmp(gpath, "/dev_flash/sys/external/flashATRAC.pic") == 0) {
        static uint8_t s_pic[0x180];
        static bool s_inited = false;
        if (!s_inited) {
            memset(s_pic, 0, sizeof(s_pic));
            /* Elf32_Ehdr (big-endian, EM_SPU = 0x0017, e_entry = 0, e_shoff = 0x40, e_shentsize = 0x28, e_shnum = 2) */
            s_pic[0x00] = 0x7F; s_pic[0x01] = 'E'; s_pic[0x02] = 'L'; s_pic[0x03] = 'F';
            s_pic[0x04] = 1;    s_pic[0x05] = 2;   s_pic[0x06] = 1;
            s_pic[0x11] = 2;    /* ET_EXEC */
            s_pic[0x13] = 0x17; /* EM_SPU */
            s_pic[0x17] = 1;    /* EV_CURRENT */
            s_pic[0x23] = 0x40; /* e_shoff */
            s_pic[0x2F] = 0x28; /* e_shentsize */
            s_pic[0x31] = 0x02; /* e_shnum */
            /* Elf32_Shdr[1] @ 0x68: SHT_PROGBITS, SHF_ALLOC|SHF_EXECINSTR, addr=0, offset=0x100, size=0x20 */
            s_pic[0x68 + 0x07] = 0x01; /* SHT_PROGBITS */
            s_pic[0x68 + 0x0B] = 0x06; /* SHF_ALLOC | SHF_EXECINSTR */
            s_pic[0x68 + 0x12] = 0x01; /* sh_offset = 0x00000100 (128-byte aligned for MFC DMA) */
            s_pic[0x68 + 0x17] = 0x20; /* sh_size = 0x20 ((0x20 & -128) + 128 = 128 bytes DMA'd) */
            s_pic[0x68 + 0x23] = 0x80; /* sh_addralign = 128 */
            /* Payload @ 0x100: SPU HLE magic sentinels intercepted in spu_indirect_branch */
            s_pic[0x100] = 'M'; s_pic[0x101] = 'S'; s_pic[0x102] = 'A'; s_pic[0x103] = 'I';
            s_pic[0x110] = 'M'; s_pic[0x111] = 'S'; s_pic[0x112] = 'A'; s_pic[0x113] = 'D';
            s_inited = true;
        }
        if (out_size) *out_size = sizeof(s_pic);
        return s_pic;
    }
    return nullptr;
}
static std::mutex g_iso_init_mu;
static int g_iso_ready = 0;
static std::string g_iso_path;
static std::unordered_map<std::string, IsoNode> g_iso_nodes;

static inline int iso_seek64(FILE* f, int64_t off, int origin) {
#ifdef _WIN32
    return _fseeki64(f, off, origin);
#else
    return fseeko(f, (off_t)off, origin);
#endif
}

static std::string iso_norm_key(const std::string& s) {
    std::string out;
    out.reserve(s.size());
    for (unsigned char c : s) {
        if (c == '\\') c = '/';
        if (c == '/' && (out.empty() || out.back() == '/')) continue;
        out.push_back((char)std::tolower(c));
    }
    while (!out.empty() && out.back() == '/') out.pop_back();
    return out;
}

static uint32_t iso_u32le(const uint8_t* p) {
    return (uint32_t)p[0] | ((uint32_t)p[1] << 8) | ((uint32_t)p[2] << 16) | ((uint32_t)p[3] << 24);
}

static void iso_scan_dir(FILE* f, uint32_t lba, uint32_t len, const std::string& prefix) {
    if (!len || len > 16u * 1024u * 1024u) return;
    std::vector<uint8_t> buf(len);
    if (iso_seek64(f, (int64_t)lba * 2048LL, SEEK_SET) != 0) return;
    if (fread(buf.data(), 1, len, f) != len) return;
    std::string pkey = iso_norm_key(prefix);
    auto& parent = g_iso_nodes[pkey];
    parent.is_dir = true;
    size_t pos = 0;
    while (pos < len) {
        uint8_t rl = buf[pos];
        if (rl == 0) {
            pos = ((pos / 2048) + 1) * 2048;
            continue;
        }
        if (pos + rl > len || rl < 34) break;
        uint32_t elba = iso_u32le(&buf[pos + 2]);
        uint32_t elen = iso_u32le(&buf[pos + 10]);
        uint8_t flags = buf[pos + 25];
        uint8_t nlen = buf[pos + 32];
        if (pos + 33 + nlen <= len && !(nlen == 1 && (buf[pos + 33] == 0 || buf[pos + 33] == 1))) {
            std::string raw((const char*)&buf[pos + 33], nlen);
            size_t semi = raw.find(';');
            if (semi != std::string::npos) raw.resize(semi);
            if (!raw.empty()) {
                bool is_dir = (flags & 2) != 0;
                std::string full = prefix.empty() ? raw : (prefix + "/" + raw);
                std::string key = iso_norm_key(full);
                auto it = g_iso_nodes.find(key);
                if (!is_dir && it != g_iso_nodes.end() && !it->second.is_dir) {
                    /* ISO9660 multi-extent file (e.g. >1 GB PS3 archives like cars3.p3r) */
                    it->second.extents.push_back({ (uint64_t)elba * 2048ULL, (uint64_t)elen });
                    it->second.size += (uint64_t)elen;
                } else {
                    IsoNode node;
                    node.name = raw;
                    node.offset = (uint64_t)elba * 2048ULL;
                    node.size = elen;
                    node.is_dir = is_dir;
                    if (!is_dir) node.extents.push_back({ (uint64_t)elba * 2048ULL, (uint64_t)elen });
                    g_iso_nodes[key] = std::move(node);
                    g_iso_nodes[pkey].children.push_back(key);
                    if (is_dir && _stricmp(raw.c_str(), "PS3_UPDATE") != 0) {
                        iso_scan_dir(f, elba, elen, full);
                    }
                }
            }
        }
        pos += rl;
    }
}

static bool iso_vfs_init(void) {
    if (g_iso_ready != 0) return g_iso_ready == 1;
    std::lock_guard<std::mutex> lk(g_iso_init_mu);
    if (g_iso_ready != 0) return g_iso_ready == 1;
    const char* p = getenv("PS3_ISO_PATH");
    if (!p || !*p) { g_iso_ready = -1; return false; }
    FILE* f = fopen(p, "rb");
    if (!f) { g_iso_ready = -1; return false; }
    uint8_t pvd[2048];
    if (iso_seek64(f, 0x8000, SEEK_SET) != 0 || fread(pvd, 1, sizeof pvd, f) != sizeof pvd || memcmp(pvd + 1, "CD001", 5) != 0) {
        fclose(f);
        g_iso_ready = -1;
        return false;
    }
    g_iso_path = p;
    uint32_t rlba = iso_u32le(pvd + 158);
    uint32_t rlen = iso_u32le(pvd + 166);
    iso_scan_dir(f, rlba, rlen, "");
    fclose(f);
    fprintf(stderr, "[fs] ISO9660 streaming VFS mounted: %s (%zu entries)\n", p, g_iso_nodes.size());
    g_iso_ready = 1;
    return true;
}

static const IsoNode* iso_lookup_guest(const char* gpath) {
    if (!iso_vfs_init()) return nullptr;
    const char* rel = nullptr;
    if (strncmp(gpath, "/dev_bdvd/", 10) == 0) rel = gpath + 10;
    else if (strcmp(gpath, "/dev_bdvd") == 0) rel = "";
    else if (strncmp(gpath, "/app_home/", 10) == 0) rel = gpath + 10;
    else if (strcmp(gpath, "/app_home") == 0) rel = "";
    else return nullptr;
    std::string k = iso_norm_key(rel);
    auto it = g_iso_nodes.find(k);
    if (it != g_iso_nodes.end()) return &it->second;
    if (!k.empty() && k.rfind("ps3_game/", 0) != 0) {
        auto it2 = g_iso_nodes.find("ps3_game/usrdir/" + k);
        if (it2 != g_iso_nodes.end()) return &it2->second;
        auto it3 = g_iso_nodes.find("ps3_game/" + k);
        if (it3 != g_iso_nodes.end()) return &it3->second;
    }
    return nullptr;
}

/* ---- C bridge so lv2 sys_fs.c can stream directly from $PS3_ISO_PATH ---- */
struct IsoSysHandle {
    bool active = false;
    FILE* f = nullptr;
    uint64_t base_off = 0;
    uint64_t size = 0;
    uint64_t pos = 0;
    const std::vector<IsoExtent>* extents = nullptr;
};
static IsoSysHandle g_iso_sys[64];
static std::mutex g_iso_sys_mu;

extern "C" int ps3_iso_open(const char* gpath, int* out_handle) {
    if (!gpath || !out_handle) return -1;
    if (!iso_vfs_init()) return -1;
    if (strncmp(gpath, "/dev_bdvd", 9) != 0 && strncmp(gpath, "/app_home", 9) != 0) return -1;
    const IsoNode* node = iso_lookup_guest(gpath);
    if (!node) return -1;
    if (node->is_dir) return 1; /* EISDIR */
    FILE* f = fopen(g_iso_path.c_str(), "rb");
    if (!f) return -1;
    std::lock_guard<std::mutex> lk(g_iso_sys_mu);
    for (int i = 0; i < 64; i++) {
        if (!g_iso_sys[i].active) {
            g_iso_sys[i].active = true;
            g_iso_sys[i].f = f;
            g_iso_sys[i].base_off = node->offset;
            g_iso_sys[i].size = node->size;
            g_iso_sys[i].pos = 0;
            g_iso_sys[i].extents = &node->extents;
            *out_handle = i + 1;
            return 0;
        }
    }
    fclose(f);
    return -1;
}

extern "C" size_t ps3_iso_read(int handle, void* dst, size_t size) {
    int idx = handle - 1;
    if (idx < 0 || idx >= 64 || !g_iso_sys[idx].active || !g_iso_sys[idx].f) return 0;
    IsoSysHandle& h = g_iso_sys[idx];
    uint64_t rem = h.pos < h.size ? (h.size - h.pos) : 0;
    uint64_t nbytes = size;
    if (nbytes > rem) nbytes = rem;
    if (nbytes == 0) return 0;
    size_t total = 0;
    if (h.extents && h.extents->size() > 1) {
        uint64_t cur = h.pos, left = nbytes, e_start = 0;
        for (const auto& ex : *h.extents) {
            uint64_t e_end = e_start + ex.size;
            if (cur < e_end && left > 0) {
                uint64_t in_ex = cur - e_start;
                uint64_t take = ex.size - in_ex;
                if (take > left) take = left;
                iso_seek64(h.f, (int64_t)(ex.offset + in_ex), SEEK_SET);
                size_t got = fread((uint8_t*)dst + total, 1, (size_t)take, h.f);
                total += got;
                cur += got;
                left -= got;
                if (got < take) break;
            }
            e_start = e_end;
        }
    } else {
        iso_seek64(h.f, (int64_t)(h.base_off + h.pos), SEEK_SET);
        total = fread(dst, 1, (size_t)nbytes, h.f);
    }
    h.pos += total;
    return total;
}

extern "C" int64_t ps3_iso_lseek(int handle, int64_t offset, int origin) {
    int idx = handle - 1;
    if (idx < 0 || idx >= 64 || !g_iso_sys[idx].active) return -1;
    IsoSysHandle& h = g_iso_sys[idx];
    int64_t np = (int64_t)h.pos;
    if (origin == SEEK_SET) np = offset;
    else if (origin == SEEK_CUR) np = (int64_t)h.pos + offset;
    else if (origin == SEEK_END) np = (int64_t)h.size + offset;
    if (np < 0) np = 0;
    if ((uint64_t)np > h.size) np = (int64_t)h.size;
    h.pos = (uint64_t)np;
    return np;
}

extern "C" int ps3_iso_fstat(int handle, uint64_t* out_size) {
    int idx = handle - 1;
    if (idx < 0 || idx >= 64 || !g_iso_sys[idx].active) return -1;
    if (out_size) *out_size = g_iso_sys[idx].size;
    return 0;
}

extern "C" int ps3_iso_stat(const char* gpath, uint64_t* out_size, int* out_is_dir) {
    if (!gpath || !iso_vfs_init()) return -1;
    if (strncmp(gpath, "/dev_bdvd", 9) != 0 && strncmp(gpath, "/app_home", 9) != 0) return -1;
    const IsoNode* node = iso_lookup_guest(gpath);
    if (!node) return -1;
    if (out_size) *out_size = node->size;
    if (out_is_dir) *out_is_dir = node->is_dir ? 1 : 0;
    return 0;
}

extern "C" void ps3_iso_close(int handle) {
    int idx = handle - 1;
    if (idx < 0 || idx >= 64) return;
    std::lock_guard<std::mutex> lk(g_iso_sys_mu);
    if (g_iso_sys[idx].active) {
        if (g_iso_sys[idx].f) fclose(g_iso_sys[idx].f);
        g_iso_sys[idx] = {};
    }
}
/* Story-cutscene movies currently open (inFamous: movies/cutscene/*.bik other than the startup splash/logo
 * videos). The file stays open for exactly as long as the movie plays; rsx_ui_overlay.c hides the pause
 * watermark while this is non-zero, so it shows in menus and startup videos but not in cutscenes. */
extern "C" volatile int g_fs_cutscene_open = 0;
static uint8_t g_fd_cut[FS_MAX];
static int fs_is_story_cutscene(const char* gpath)
{
    const char* d = strstr(gpath, "/movies/cutscene/");
    if (!d) return 0;
    const char* name = d + 17;
    if (!strstr(name, ".bik")) return 0;
    return strncmp(name, "splash_", 7) != 0 && strncmp(name, "infamous_logo", 13) != 0;
}
static char    g_fd_path[FS_MAX][192];   /* guest path per fd (diagnostics) */   /* 1 if this fd is an open .usm movie (read tracker) */
static DIR*  g_dirs[FS_MAX];
static char  g_dir_path[FS_MAX][1024];   /* host path per open dir (for readdir stat) */

static int fd_alloc_file(FILE* f)
{
    for (int i = 3; i < FS_MAX; i++) if (!g_files[i] && !g_dirs[i] && !g_iso_dir[i].active) { g_files[i] = f; return i; }
    return -1;
}
static int fd_alloc_dir(DIR* d)
{
    for (int i = 3; i < FS_MAX; i++) if (!g_files[i] && !g_dirs[i] && !g_iso_dir[i].active) { g_dirs[i] = d; return i; }
    return -1;
}
static int fd_alloc_iso_dir(void)
{
    for (int i = 3; i < FS_MAX; i++) if (!g_files[i] && !g_dirs[i] && !g_iso_dir[i].active) { g_iso_dir[i].active = true; return i; }
    return -1;
}

extern "C" int ps3_fs_skip_intro_logo(const char* gpath)
{
    static const bool enabled = [] {
        const char* option = getenv("RAMAPORT_SKIP_INTRO");
        return option && *option && *option != '0';
    }();
    if (!enabled || !gpath) return 0;
    char low[1024];
    size_t n = 0;
    for (; gpath[n] && n + 1 < sizeof(low); ++n) {
        char c = gpath[n];
        if (c == '\\') c = '/';
        low[n] = (c >= 'A' && c <= 'Z') ? (char)(c + 'a' - 'A') : c;
    }
    low[n] = '\0';
    if (gpath[n] || !strstr(low, "/movies/")) return 0;
    const char* name = strrchr(low, '/') + 1;
    static const char* const logos[] = {"disney", "pixar", "thq", "incin"};
    for (const char* logo : logos) {
        size_t len = strlen(logo);
        if (strncmp(name, logo, len) != 0) continue;
        const char* suffix = name + len;
        return !strcmp(suffix, ".bik") || !strcmp(suffix, "_w.bik") ||
               !strcmp(suffix, "_720p.bik");
    }
    return 0;
}

/* ---- handlers ---- */
static void cellFsOpen(ppu_context* ctx)
{
    char gpath[1024], hpath[1100];
    guest_strcpy(gpath, (uint32_t)ctx->gpr[3], sizeof gpath);
    uint32_t flags  = (uint32_t)ctx->gpr[4];
    uint32_t fd_ptr = (uint32_t)ctx->gpr[5];

    if (ps3_fs_skip_intro_logo(gpath)) {
        fprintf(stderr, "[fs] RAMAPORT_SKIP_INTRO: skipping '%s'\n", gpath);
        ctx->gpr[3] = (uint64_t)(int64_t)CELL_FS_ENOENT;
        return;
    }

    if ((flags & 0x3) == CELL_FS_O_RDONLY && iso_vfs_init() &&
        (strncmp(gpath, "/dev_bdvd", 9) == 0 || strncmp(gpath, "/app_home", 9) == 0)) {
        const IsoNode* node = iso_lookup_guest(gpath);
        if (!node) {
            ctx->gpr[3] = (uint64_t)(int64_t)CELL_FS_ENOENT;
            return;
        }
        if (node->is_dir) {
            ctx->gpr[3] = (uint64_t)(int64_t)CELL_FS_EISDIR;
            return;
        }
        FILE* f = fopen(g_iso_path.c_str(), "rb");
        if (!f) { ctx->gpr[3] = (uint64_t)(int64_t)CELL_FS_EIO; return; }
        int fd = fd_alloc_file(f);
        if (fd < 0) { fclose(f); ctx->gpr[3] = (uint64_t)(int64_t)CELL_FS_EIO; return; }
        g_iso_fd[fd] = { true, node->offset, node->size, 0, &node->extents };
        iso_seek64(f, (int64_t)node->offset, SEEK_SET);
        if (fd_ptr) vm_write32(fd_ptr, (uint32_t)fd);
        strncpy(g_fd_path[fd], gpath, sizeof g_fd_path[fd] - 1);
        g_fd_path[fd][sizeof g_fd_path[fd] - 1] = 0;
        fprintf(stderr, "[fs] ISO open '%s' -> fd %d (size=%llu)\n", gpath, fd, (unsigned long long)node->size);
        ctx->gpr[3] = CELL_OK;
        return;
    }

    host_path(hpath, sizeof hpath, gpath);

    /* NPDRM: see the note in sys_fs.c -- an EDAT is decrypted once into a cache
     * file and that is opened in its place. */
    { char dec_path[1200];
      const char* use = edat_resolve(hpath, dec_path, sizeof dec_path);
      if (use != hpath) snprintf(hpath, sizeof hpath, "%s", use); }

    /* fopen() mode strings can't express the PS3/POSIX open semantics (e.g.
     * O_WRONLY without create+truncate, or O_CREAT without O_TRUNC), so build
     * real open() flags from the access mode (low 2 bits) + the modifiers, then
     * wrap the fd in a FILE* with fdopen() (which neither creates nor truncates
     * -- that was already decided by open()). */
    int acc = flags & 0x3;
    int oflags = (acc == CELL_FS_O_RDWR)   ? O_RDWR
               : (acc == CELL_FS_O_WRONLY) ? O_WRONLY : O_RDONLY;
    if (flags & CELL_FS_O_CREAT)  oflags |= O_CREAT;
    if (flags & CELL_FS_O_TRUNC)  oflags |= O_TRUNC;
    if (flags & CELL_FS_O_APPEND) oflags |= O_APPEND;

    /* A bare device root ("/dev_bdvd") resolves to a DIRECTORY, and open() on a
     * directory fails on Windows. Real cellFsOpen answers EISDIR there, and a
     * title reads that as "the medium is mounted" -- YDKJ probes the disc this
     * way before loading its Scaleform UI and FMOD banks, so the ENOENT it got
     * instead read as "no disc" and it drew nothing but a clear colour.
     * S_IFMT/S_IFDIR rather than S_ISDIR: MSVC's CRT does not define the macro. */
    {
        struct stat _dst;
        if (stat(hpath, &_dst) == 0 && (_dst.st_mode & S_IFMT) == S_IFDIR) {
            ctx->gpr[3] = (uint64_t)(int64_t)CELL_FS_EISDIR;
            return;
        }
    }
    int hfd = open(hpath, oflags | O_BINARY, 0666);
    if (hfd < 0) {
        uint64_t syn_size = 0;
        const uint8_t* syn_data = (acc == CELL_FS_O_RDONLY) ? fs_lookup_synthetic_flash_file(gpath, &syn_size) : nullptr;
        if (syn_data) {
            int fd = fd_alloc_file((FILE*)(uintptr_t)1);
            if (fd < 0) { ctx->gpr[3] = (uint64_t)(int64_t)CELL_FS_EIO; return; }
            g_mem_fd[fd] = { true, syn_data, syn_size, 0 };
            if (fd_ptr) vm_write32(fd_ptr, (uint32_t)fd);
            strncpy(g_fd_path[fd], gpath, sizeof g_fd_path[fd] - 1);
            g_fd_path[fd][sizeof g_fd_path[fd] - 1] = 0;
            fprintf(stderr, "[fs] synthetic firmware open '%s' -> fd %d (size=%llu)\n",
                    gpath, fd, (unsigned long long)syn_size);
            ctx->gpr[3] = CELL_OK;
            return;
        }
        fprintf(stderr, "[fs] open FAIL '%s' -> '%s'\n", gpath, hpath);
        ctx->gpr[3] = (uint64_t)(int64_t)CELL_FS_ENOENT; return;
    }
    const char* fmode = (acc == CELL_FS_O_RDWR)
                        ? ((flags & CELL_FS_O_APPEND) ? "ab+" : "rb+")
                        : (acc == CELL_FS_O_WRONLY)
                          ? ((flags & CELL_FS_O_APPEND) ? "ab" : "wb")
                          : "rb";
    FILE* f = fdopen(hfd, fmode);
    if (!f) {
        close(hfd);
        ctx->gpr[3] = (uint64_t)(int64_t)CELL_FS_EIO; return;
    }
    int fd = fd_alloc_file(f);
    if (fd < 0) { fclose(f); ctx->gpr[3] = (uint64_t)(int64_t)CELL_FS_EIO; return; }
    if (fd_ptr) vm_write32(fd_ptr, (uint32_t)fd);
    g_fd_usm[fd] = (strstr(gpath, ".usm") != nullptr) ? 1 : 0;
    g_fd_cut[fd] = (uint8_t)fs_is_story_cutscene(gpath);
    if (g_fd_cut[fd]) g_fs_cutscene_open++;
    /* FS_CALLER=1: name the guest function that opened each file. A title whose
     * streaming layer opens a file and never reads it (You Don't Know Jack's
     * movies) is diagnosed from the opener: its sibling read path is the one
     * that is not running. */
    if (fd >= 0 && fd < FS_MAX) { strncpy(g_fd_path[fd], gpath, sizeof g_fd_path[fd]-1); g_fd_path[fd][sizeof g_fd_path[fd]-1]=0; }
    { char who[64] = "?";
      if (getenv("FS_CALLER")) { ppu_guest_caller(who, sizeof who);
          fprintf(stderr, "[fs] open '%s' -> fd %d  (opened by %s)\n", gpath, fd, who);
          /* FS_STACK=<substr>: every open funnels through one guest wrapper, so
           * one caller level says nothing about WHICH subsystem wanted the file.
           * Dump the guest call chain for the opens that matter. */
          { const char* want = getenv("FS_STACK");
            if (want && *want && strstr(gpath, want)) ydkj_host_bt("fs-open");
          } }
      else fprintf(stderr, "[fs] open '%s' -> fd %d\n", gpath, fd); }
    if (getenv("PS3_FSLOG_BT") && strstr(gpath, ".usm")) {
        /* Resolve to GUEST functions (raw host RVAs are useless here): this tells us
         * which criMv/criFs function opened the movie, so the reader-attach path
         * (stream+0x10, never wired => movie opened but never read) can be found. */
        fprintf(stderr,"[USMBT] open '%s' -> fd %d\n", gpath, fd); fflush(stderr);
        ydkj_host_bt("usm-open");
    }
    ctx->gpr[3] = CELL_OK;
}

/* cellFsSdataOpen(path, flags, fd*, arg*, size): opens a PS3 SDATA/EDAT
 * encrypted-data file and returns an fd whose reads yield the DECRYPTED
 * plaintext. LBP 1.30 stores its SPU job code modules inside patch.sdat (an
 * FSHb container, zlib-compressed C0DEC0DE modules) and opens it via this call;
 * leaving it faked (default CELL_OK, no handle) meant the container was never
 * read -> zero job modules loaded -> every SPU physics job dispatched into an
 * empty code buffer -> the loading freeze.
 *
 * Our run env's PS3_HDD0_ROOT (RPCS3 dev_hdd0) already holds patch.sdat in
 * DECRYPTED form (magic "FSHb", not "NPD"), so we just open it read-only --
 * no EDAT decryption needed. (A title supplying a still-encrypted NPD .sdat
 * would need the SDATA block cipher; not required here.) The license `arg`
 * (gpr[6]) and its size (gpr[7]) are ignored. */
static void cellFsSdataOpen(ppu_context* ctx)
{
    char gpath[1024], hpath[1100];
    guest_strcpy(gpath, (uint32_t)ctx->gpr[3], sizeof gpath);
    uint32_t fd_ptr = (uint32_t)ctx->gpr[5];
    host_path(hpath, sizeof hpath, gpath);

    /* Same NPDRM step cellFsOpen does: an encrypted container is decrypted once
     * into a cache file and that is opened in its place. This used to be a
     * second, weaker decryptor local to this function (sdata_decrypt below),
     * which handled the self-keyed SDATA form only and refused every real EDAT
     * -- so a title whose data file was EDAT rather than SDATA got "success
     * without a handle" here while the very same file opened fine through
     * cellFsOpen. One decryptor, reached from both doors. */
    { char dec_path[1200];
      const char* use = edat_resolve(hpath, dec_path, sizeof dec_path);
      if (use != hpath) snprintf(hpath, sizeof hpath, "%s", use); }

    int hfd = open(hpath, O_RDONLY | O_BINARY, 0666);
    if (hfd < 0) {
        fprintf(stderr, "[fs] SdataOpen FAIL '%s' -> '%s'\n", gpath, hpath);
        ctx->gpr[3] = (uint64_t)(int64_t)CELL_FS_ENOENT; return;
    }
    FILE* f = fdopen(hfd, "rb");
    if (!f) { close(hfd); ctx->gpr[3] = (uint64_t)(int64_t)CELL_FS_EIO; return; }
    /* If the file IS still NPD-encrypted, we can't serve it plaintext here --
     * warn loudly rather than hand back ciphertext the title will choke on.
     * Use portable fread/fseek (POSIX read()/ssize_t aren't available under the
     * exe's compiler). */
    unsigned char magic[4] = {0};
    size_t got = fread(magic, 1, 4, f);
    fseek(f, 0, SEEK_SET);
    if (got == 4 && magic[0]=='N' && magic[1]=='P' && magic[2]=='D') {
        /* NPD-encrypted SDATA: decrypt it in full and serve the plaintext from
         * an anonymous tmpfile so the title's reads see the real container. */
        fseek(f, 0, SEEK_END); long enc_sz = ftell(f); fseek(f, 0, SEEK_SET);
        uint8_t* enc = (enc_sz > 0) ? (uint8_t*)malloc((size_t)enc_sz) : nullptr;
        size_t rd = enc ? fread(enc, 1, (size_t)enc_sz, f) : 0;
        fclose(f);
        size_t dec_sz = 0;
        uint8_t* dec = (enc && rd == (size_t)enc_sz) ? sdata_decrypt(enc, rd, &dec_sz) : nullptr;
        free(enc);
        if (!dec) {
            fprintf(stderr, "[fs] SdataOpen '%s' NPD decrypt FAILED (unsupported "
                    "EDAT/needs license); returning success without a handle\n", gpath);
            ctx->gpr[3] = CELL_OK; return;   /* don't feed the title ciphertext */
        }
        char dmagic[4] = {0};
        if (dec_sz >= 4) memcpy(dmagic, dec, 4);
        FILE* tf = tmpfile();
        if (!tf || fwrite(dec, 1, dec_sz, tf) != dec_sz) {
            if (tf) fclose(tf); free(dec);
            ctx->gpr[3] = (uint64_t)(int64_t)CELL_FS_EIO; return;
        }
        free(dec);
        rewind(tf);
        int fd = fd_alloc_file(tf);
        if (fd < 0) { fclose(tf); ctx->gpr[3] = (uint64_t)(int64_t)CELL_FS_EIO; return; }
        if (fd_ptr) vm_write32(fd_ptr, (uint32_t)fd);
        fprintf(stderr, "[fs] SdataOpen '%s' -> fd %d (NPD decrypted, 0x%zX bytes, magic '%c%c%c%c')\n",
                gpath, fd, dec_sz,
                dmagic[0]?dmagic[0]:'?', dmagic[1]?dmagic[1]:'?',
                dmagic[2]?dmagic[2]:'?', dmagic[3]?dmagic[3]:'?');
        ctx->gpr[3] = CELL_OK;
        return;
    }
    int fd = fd_alloc_file(f);
    if (fd < 0) { fclose(f); ctx->gpr[3] = (uint64_t)(int64_t)CELL_FS_EIO; return; }
    if (fd_ptr) vm_write32(fd_ptr, (uint32_t)fd);
    fprintf(stderr, "[fs] SdataOpen '%s' -> fd %d (magic %c%c%c%c)\n", gpath, fd,
            magic[0]?magic[0]:'?', magic[1]?magic[1]:'?', magic[2]?magic[2]:'?', magic[3]?magic[3]:'?');
    ctx->gpr[3] = CELL_OK;
}

static void cellFsClose(ppu_context* ctx)
{
    int fd = (int)(uint32_t)ctx->gpr[3];
    if (getenv("FS_CALLER")) { char w[64]="?"; ppu_guest_caller(w,sizeof w);
        fprintf(stderr, "[fs] close fd=%d  (by %s)\n", fd, w); }
    if (fd >= 0 && fd < FS_MAX && g_files[fd]) {
        if (g_mem_fd[fd].active) {
            g_mem_fd[fd] = {};
            g_files[fd] = nullptr;
            ctx->gpr[3] = CELL_OK;
            return;
        }
        if (g_fd_usm[fd] && getenv("PS3_FSLOG_READS")) fprintf(stderr, "[USMRD] CLOSE usm fd=%d\n", fd);
        fclose(g_files[fd]); g_files[fd] = nullptr; g_fd_usm[fd] = 0;
        g_iso_fd[fd] = {};
        if (g_fd_cut[fd]) { g_fd_cut[fd] = 0; if (g_fs_cutscene_open > 0) g_fs_cutscene_open--; }
    }
    ctx->gpr[3] = CELL_OK;
}

/* Pre-fault a guest range so the kernel can write into it.
 *
 * The flat VM is MEM_RESERVEd and each page is committed on FIRST ACCESS by a
 * vectored exception handler. That covers CPU access from lifted code, but
 * fread/fwrite move data through the kernel, and a kernel write to a reserved
 * page does not raise a user-mode exception -- the I/O just fails, returning 0
 * with ferror set. Twisted Metal hit this on every read whose destination the
 * guest had not touched yet: read 1 of a file succeeded, read 2 into a fresh
 * page came back n=0 eof=0 err=1, and the title logged its own
 * "Short read ... Possible reasons include disc eject" and gave up.
 *
 * Touch each page read-then-write so the fault happens here, in user mode,
 * where the handler can commit it. Read-then-write rather than a plain store so
 * nothing already in the buffer is disturbed. */
static inline void fs_prefault(uint32_t buf, uint64_t len)
{
    if (!vm_base || !len) return;
    volatile uint8_t* p = (volatile uint8_t*)(vm_base + buf);
    for (uint64_t o = 0; o < len; o += 0x1000) p[o] = p[o];
    p[len - 1] = p[len - 1];
}

static void cellFsRead(ppu_context* ctx)
{
    int fd          = (int)(uint32_t)ctx->gpr[3];
    uint32_t buf    = (uint32_t)ctx->gpr[4];
    uint64_t nbytes = ctx->gpr[5];
    uint32_t nread_ptr = (uint32_t)ctx->gpr[6];
    if (fd < 0 || fd >= FS_MAX || !g_files[fd]) { ctx->gpr[3] = (uint64_t)(int64_t)CELL_FS_EIO; return; }
    if (g_mem_fd[fd].active) {
        if (ppu_vm_size && (uint64_t)buf + nbytes > ppu_vm_size) nbytes = ppu_vm_size - buf;
        uint64_t rem = g_mem_fd[fd].pos < g_mem_fd[fd].size ? (g_mem_fd[fd].size - g_mem_fd[fd].pos) : 0;
        if (nbytes > rem) nbytes = rem;
        if (nbytes > 0) {
            fs_prefault(buf, nbytes);
            memcpy(vm_base + buf, g_mem_fd[fd].data + g_mem_fd[fd].pos, (size_t)nbytes);
            g_mem_fd[fd].pos += nbytes;
        }
        if (nread_ptr) vm_write64(nread_ptr, nbytes);
        ctx->gpr[3] = CELL_OK;
        return;
    }
    if (g_iso_fd[fd].active) {
        if (ppu_vm_size && (uint64_t)buf + nbytes > ppu_vm_size) nbytes = ppu_vm_size - buf;
        uint64_t rem = g_iso_fd[fd].pos < g_iso_fd[fd].size ? (g_iso_fd[fd].size - g_iso_fd[fd].pos) : 0;
        if (nbytes > rem) nbytes = rem;
        size_t total = 0;
        if (nbytes > 0) {
            fs_prefault(buf, nbytes);
            if (g_iso_fd[fd].extents && g_iso_fd[fd].extents->size() > 1) {
                uint64_t cur = g_iso_fd[fd].pos;
                uint64_t left = nbytes;
                uint64_t e_start = 0;
                for (const auto& ex : *g_iso_fd[fd].extents) {
                    uint64_t e_end = e_start + ex.size;
                    if (cur < e_end && left > 0) {
                        uint64_t in_ex = cur - e_start;
                        uint64_t take = ex.size - in_ex;
                        if (take > left) take = left;
                        iso_seek64(g_files[fd], (int64_t)(ex.offset + in_ex), SEEK_SET);
                        size_t got = fread(vm_base + buf + total, 1, (size_t)take, g_files[fd]);
                        total += got;
                        cur += got;
                        left -= got;
                        if (got < take) break;
                    }
                    e_start = e_end;
                }
            } else {
                iso_seek64(g_files[fd], (int64_t)(g_iso_fd[fd].base_off + g_iso_fd[fd].pos), SEEK_SET);
                total = fread(vm_base + buf, 1, (size_t)nbytes, g_files[fd]);
            }
            g_iso_fd[fd].pos += total;
        }
        if (nread_ptr) vm_write64(nread_ptr, total);
        ctx->gpr[3] = CELL_OK;
        return;
    }
    uint64_t raw_nbytes = ctx->gpr[5];
    long fpos_before = ftell(g_files[fd]);
    if (ppu_vm_size && (uint64_t)buf + nbytes > ppu_vm_size) nbytes = ppu_vm_size - buf;
    fs_prefault(buf, nbytes);
    const unsigned long long _hz0 = hz_tsc();   /* v225A */
    size_t n = fread(vm_base + buf, 1, (size_t)nbytes, g_files[fd]);   /* raw bytes, no swap */
    { const long long _hzd = (long long)(hz_tsc() - _hz0); hz_add(HZ_FS_TSC, _hzd); hz_add(HZ_FS_N, 1); hz_add(HZ_FS_BYTES, (long long)n);
      if (ps3_hz_is_main()) { hz_add(HZ_FS_MAIN_TSC, _hzd); hz_add(HZ_FS_MAIN_N, 1); } }
    /* v114 FS_READ_DELAY_MS=<ms> (default 0 = off): CAUSAL TEST, not a fix. Sleep after every exactly-64 KB
     * read (the FIOS world-streaming chunks of infamous1.psarc_s; loading reads are ~490 KB and unaffected).
     * If the world-movement hitches get longer by about the added burst time, streaming speed causes them. */
    { static long dms = -1;
      if (dms < 0) { const char* e = getenv("FS_READ_DELAY_MS"); dms = e ? atol(e) : 0; if (dms < 0) dms = 0;
                     if (dms) fprintf(stderr, "[fs] v114 CAUSAL TEST: +%ld ms after every 64 KB read (FS_READ_DELAY_MS)\n", dms); }
      if (dms && nbytes == 65536) std::this_thread::sleep_for(std::chrono::milliseconds(dms)); }
    /* PS3_FSLOG_EOF=<fd>,<bytes>: report end-of-file past <bytes> on one descriptor.
     * The intro cinematic is 28 seconds and this port renders it at a few frames
     * a second, so it cannot be watched to its end -- truncating the stream makes
     * the demuxer see EOF and the movie finish, which is what advances the title
     * to whatever follows the intro. Deliberately a testing knob, not a fix. */
    { static int efd = -2; static long elim = 0;
      if (efd == -2) { const char* e = getenv("PS3_FSLOG_EOF");
          if (e) { efd = atoi(e); const char* c = strchr(e, 44); elim = c ? atol(c + 1) : 0; }
          else efd = -1; }
      if (efd >= 0 && fd == efd && elim > 0 && fpos_before >= elim) {
          static int once = 0;
          if (!once++) fprintf(stderr, "[fs] PS3_FSLOG_EOF: fd=%d truncated at %ld bytes\n", fd, elim);
          n = 0;
      } }
    if (g_fd_usm[fd] && getenv("PS3_FSLOG_READS")) fprintf(stderr, "[USMRD] READ usm fd=%d nbytes=%llu -> %zu magic=%02X%02X%02X%02X pos=%ld lr=0x%08X\n", fd, (unsigned long long)nbytes, n, vm_base[buf], vm_base[buf+1], vm_base[buf+2], vm_base[buf+3], fpos_before, (uint32_t)ctx->lr);
    /* PS3_FSLOG_READS=<fd>: log every read on one descriptor. PS3_FSLOG caps at 20
     * lines and they are all spent before a movie ever opens, so it cannot
     * answer "is the streamer reading the .avi". */
    { static int wfd = -2;
      if (wfd == -2) { const char* e = getenv("PS3_FSLOG_READS"); wfd = e ? atoi(e) : -1; }
      if (wfd >= 0 && fd == wfd)
          fprintf(stderr, "[fsread] fd=%d want=%llu got=%zu pos=%ld\n",
                  fd, (unsigned long long)nbytes, n, fpos_before); }
    if (getenv("PS3_FSLOG")) { static int _fd=0; if((_fd < 20 && _fd++ < 20)) fprintf(stderr,"[FSDBG] fd=%d raw_nbytes=0x%llX clamped=0x%llX buf=0x%08X fpos_before=%ld n=%zu eof=%d err=%d\n", fd,(unsigned long long)raw_nbytes,(unsigned long long)nbytes,buf,fpos_before,n,feof(g_files[fd]),ferror(g_files[fd])); }
#ifdef _WIN32
    if (getenv("PS3_FSLOG") && buf==0 && raw_nbytes>0x10000) { static int _b=0; if((_b < 2 && _b++ < 2)){ void* fr[30]; unsigned short nn=RtlCaptureStackBackTrace(0,30,fr,0); uintptr_t mb=(uintptr_t)GetModuleHandleA(0); fprintf(stderr,"[FSBT] null-buf read caller rvas:"); for(unsigned short i=0;i<nn&&i<16;i++) fprintf(stderr," %llX",(unsigned long long)((uintptr_t)fr[i]-mb)); fprintf(stderr,"\n"); } }
#endif
    /* Per-fd totals, not just the first 50 lines. The flat cap made "this file is
     * opened and never read" unfalsifiable: reads on a later-opened fd fall off
     * the end of the log and look identical to reads that never happen.
     * FS_READ_ALL=1 logs every read; otherwise a per-fd first-read line plus a
     * periodic summary is enough to tell the two apart. */
    { static uint64_t tot=0; static int _n=0;
      static uint64_t per_fd[64]; static uint32_t cnt_fd[64];
      tot+=n;
      if (fd>=0 && fd<64) { per_fd[fd]+=n; cnt_fd[fd]++; }
      int first_for_fd = (fd>=0 && fd<64 && cnt_fd[fd]==1);
      if((_n < 50 && _n++ < 50) || first_for_fd || getenv("FS_READ_ALL"))
        fprintf(stderr,"[fs] read fd=%d nbytes=%llu -> %zu (magic=%02X%02X%02X%02X, total=%llu)%s\n",
                fd,(unsigned long long)nbytes,n,vm_base[buf],vm_base[buf+1],vm_base[buf+2],vm_base[buf+3],
                (unsigned long long)tot, first_for_fd?"  <= FIRST READ ON THIS FD":"");
      if (getenv("FS_READ_PATH") && fd>=0 && fd<64 && g_fd_path[fd][0])
          fprintf(stderr, "        from %s\n", g_fd_path[fd]);
      if ((_n % 2000)==0) { fprintf(stderr,"[fs] read summary after %d reads:",_n);
          for (int i=0;i<64;i++) if (cnt_fd[i]) fprintf(stderr," fd%d=%ux/%lluB",i,cnt_fd[i],(unsigned long long)per_fd[i]);
          fprintf(stderr,"\n"); } }
    if (getenv("PS3_FSLOG_TOC") && nbytes >= 50000) {  /* data.toc read -> who parses it? */
        fprintf(stderr, "[TOC] data.toc read into buf=0x%08X n=%zu; lr=0x%08llX; guest-stack RAs:\n", buf, n, (unsigned long long)ctx->lr);
        uint32_t sp = (uint32_t)ctx->gpr[1];
        for (uint32_t i = 0; i < 128 && sp + i*4 + 4 <= ppu_vm_size; i++) {
            uint32_t a = sp + i*4; uint32_t w = (vm_base[a]<<24)|(vm_base[a+1]<<16)|(vm_base[a+2]<<8)|vm_base[a+3];
            if (w >= 0x10000u && w < 0x600000u) fprintf(stderr, "[TOC]   ra 0x%08X (@sp+0x%X)\n", w, i*4);
        }
    }
    if (nread_ptr) vm_write64(nread_ptr, n);
    ctx->gpr[3] = CELL_OK;
}

static void cellFsWrite(ppu_context* ctx)
{
    int fd          = (int)(uint32_t)ctx->gpr[3];
    uint32_t buf    = (uint32_t)ctx->gpr[4];
    uint64_t nbytes = ctx->gpr[5];
    uint32_t nwr_ptr = (uint32_t)ctx->gpr[6];
    if (fd < 0 || fd >= FS_MAX || !g_files[fd]) { ctx->gpr[3] = (uint64_t)(int64_t)CELL_FS_EIO; return; }
    fs_prefault(buf, nbytes);   /* kernel READS the buffer; same reserved-page trap */
    size_t n = fwrite(vm_base + buf, 1, (size_t)nbytes, g_files[fd]);
    /* DIAGNOSTIC (PS3_FSLOG_BT=1): dump the guest back-chain when the game logs the
     * render-config failure, to locate setScreenRenderTargetInternal & the config obj. */
    if (getenv("PS3_FSLOG_BT") && buf && nbytes > 0 && nbytes < 4096 && vm_base) {
        char tmp[256]; uint32_t nn = (uint32_t)(nbytes < 255 ? nbytes : 255);
        memcpy(tmp, vm_base + buf, nn); tmp[nn] = 0;
        if (strstr(tmp,"config") || strstr(tmp,"Config") || strstr(tmp,"Mystery") ||
            strstr(tmp,"downsample") || strstr(tmp,"RenderTarget")) {
            uint32_t sp = (uint32_t)ctx->gpr[1];
            fprintf(stderr, "[cfgbt] write \"%.60s\" lr=0x%08X sp=0x%08X\n", tmp, (uint32_t)ctx->lr, sp);
            for (int i = 0; i < 24 && sp && sp < 0x10000000u; i++) {
                uint32_t nsp; memcpy(&nsp, vm_base + sp, 4);
                nsp = ((nsp>>24)&0xFF)|((nsp>>8)&0xFF00)|((nsp<<8)&0xFF0000)|((nsp<<24)&0xFF000000);
                if (nsp <= sp || nsp >= 0x10000000u) break;
                uint32_t lr; memcpy(&lr, vm_base + nsp + 0x10, 4);
                lr = ((lr>>24)&0xFF)|((lr>>8)&0xFF00)|((lr<<8)&0xFF0000)|((lr<<24)&0xFF000000);
                fprintf(stderr, "[cfgbt]   #%d lr=0x%08X\n", i, lr);
                sp = nsp;
            }
            fflush(stderr);
        }
    }
    if (nwr_ptr) vm_write64(nwr_ptr, n);
    ctx->gpr[3] = CELL_OK;
}

/* cellFsFGetBlockSize(int fd, u64* sector_size, u64* block_size)
 * cellFsGetBlockSize(const char* path, u64* sector_size, u64* block_size)
 *
 * Titles ask the filesystem what granularity it wants and then size and ALIGN
 * their reads to the answer. Left unregistered, the call fell through to the
 * unresolved-NID path: the out-params were never written, so the title read
 * whatever was already in them.
 *
 * The Orange Box's chooser does exactly this. With no answer it re-seeks to
 * offset 0 and re-reads the same 64 KB of APP_CHOOSER.GRP forever -- 241,997
 * reads and 15.86 GB of I/O against a 4 MB file in one run -- because the
 * offset arithmetic it derives from the block size collapses to zero.
 *
 * Both out-params are u64 and big-endian, so they go through vm_write64.
 * PS3_FS_BLOCK_SIZE overrides the value for a title that wants a different
 * granularity. */
static void fs_report_block_size(ppu_context* ctx, uint32_t sec_ptr, uint32_t blk_ptr)
{
    static uint64_t bs = 0;
    if (!bs) {
        const char* e = getenv("PS3_FS_BLOCK_SIZE");
        bs = (e && *e) ? (uint64_t)strtoull(e, nullptr, 0) : 4096ull;
        if (!bs) bs = 4096ull;
    }
    if (sec_ptr) vm_write64(sec_ptr, bs);
    if (blk_ptr) vm_write64(blk_ptr, bs);
    ctx->gpr[3] = CELL_OK;
}

static void cellFsFGetBlockSize(ppu_context* ctx)
{
    int fd = (int)(uint32_t)ctx->gpr[3];
    if (fd < 0 || fd >= FS_MAX || !g_files[fd]) {
        ctx->gpr[3] = (uint64_t)(int64_t)CELL_FS_EIO;
        return;
    }
    fs_report_block_size(ctx, (uint32_t)ctx->gpr[4], (uint32_t)ctx->gpr[5]);
}

static void cellFsGetBlockSize(ppu_context* ctx)
{
    /* Path variant: the answer does not depend on the file, only the device,
     * and every mount we serve is backed by the same host filesystem. */
    fs_report_block_size(ctx, (uint32_t)ctx->gpr[4], (uint32_t)ctx->gpr[5]);
}

static void cellFsLseek(ppu_context* ctx)
{
    int fd        = (int)(uint32_t)ctx->gpr[3];
    int64_t off   = (int64_t)ctx->gpr[4];
    uint32_t wh   = (uint32_t)ctx->gpr[5];
    uint32_t pos_ptr = (uint32_t)ctx->gpr[6];
    if (fd < 0 || fd >= FS_MAX || !g_files[fd]) { ctx->gpr[3] = (uint64_t)(int64_t)CELL_FS_EIO; return; }
    if (g_mem_fd[fd].active) {
        int64_t next = (wh == CELL_FS_SEEK_END) ? ((int64_t)g_mem_fd[fd].size + off)
                     : (wh == CELL_FS_SEEK_CUR) ? ((int64_t)g_mem_fd[fd].pos + off)
                     : off;
        if (next < 0) next = 0;
        if ((uint64_t)next > g_mem_fd[fd].size) next = (int64_t)g_mem_fd[fd].size;
        g_mem_fd[fd].pos = (uint64_t)next;
        if (pos_ptr) vm_write64(pos_ptr, g_mem_fd[fd].pos);
        ctx->gpr[3] = CELL_OK;
        return;
    }
    if (g_iso_fd[fd].active) {
        int64_t next = (wh == CELL_FS_SEEK_END) ? ((int64_t)g_iso_fd[fd].size + off)
                     : (wh == CELL_FS_SEEK_CUR) ? ((int64_t)g_iso_fd[fd].pos + off)
                     : off;
        if (next < 0) next = 0;
        if ((uint64_t)next > g_iso_fd[fd].size) next = (int64_t)g_iso_fd[fd].size;
        g_iso_fd[fd].pos = (uint64_t)next;
        if (pos_ptr) vm_write64(pos_ptr, g_iso_fd[fd].pos);
        ctx->gpr[3] = CELL_OK;
        return;
    }
    if (getenv("FS_CALLER")) { char w[64]="?"; ppu_guest_caller(w,sizeof w);
        fprintf(stderr, "[fs] lseek fd=%d off=%lld whence=%u  (by %s)\n", fd, (long long)off, wh, w); }
    int worigin = (wh == CELL_FS_SEEK_END) ? SEEK_END : (wh == CELL_FS_SEEK_CUR) ? SEEK_CUR : SEEK_SET;
#ifdef _WIN32
    _fseeki64(g_files[fd], off, worigin);
    int64_t p = _ftelli64(g_files[fd]);
#else
    fseeko(g_files[fd], (off_t)off, worigin);
    int64_t p = (int64_t)ftello(g_files[fd]);
#endif
    if (pos_ptr) vm_write64(pos_ptr, (uint64_t)p);
    ctx->gpr[3] = CELL_OK;
}

/* CellFsStat is 0x34 (52) bytes, 4-byte aligned -- the s64/u64 members are
 * be_t<...,4> so there is NO 4-byte pad after gid (verified vs RPCS3:
 * CHECK_SIZE_ALIGN(CellFsStat, 52, 4)). Laying it out 8-byte-aligned (0x38,
 * pad@0x0C) shifts size/blksize +4 and overruns the struct by 4 bytes -- games
 * that embed a CellFsStat inside a larger object (e.g. Dantelion's
 * DLFileDeviceStream, stat@obj+0xD8) then have the trailing blksize clobber the
 * field right after the stat (the fd at obj+0x10c), which later fails lseek.
 * Layout: mode@0 uid@4 gid@8 atime@0x0C mtime@0x14 ctime@0x1C size@0x24 blksize@0x2C. */
static void write_stat(uint32_t sb, uint32_t mode, uint64_t size)
{
    vm_write32(sb + 0x00, mode);
    vm_write32(sb + 0x04, 0);            /* uid */
    vm_write32(sb + 0x08, 0);            /* gid */
    vm_write64(sb + 0x0C, 0);            /* atime */
    vm_write64(sb + 0x14, 0);            /* mtime */
    vm_write64(sb + 0x1C, 0);            /* ctime */
    vm_write64(sb + 0x24, size);         /* size */
    vm_write64(sb + 0x2C, 0x200);        /* blksize */
}

static void cellFsStat(ppu_context* ctx)
{
    char gpath[1024], hpath[1100];
    guest_strcpy(gpath, (uint32_t)ctx->gpr[3], sizeof gpath);
    uint32_t sb = (uint32_t)ctx->gpr[4];
    if (ps3_fs_skip_intro_logo(gpath)) {
        ctx->gpr[3] = (uint64_t)(int64_t)CELL_FS_ENOENT;
        return;
    }
    if (iso_vfs_init() && (strncmp(gpath, "/dev_bdvd", 9) == 0 || strncmp(gpath, "/app_home", 9) == 0)) {
        const IsoNode* node = iso_lookup_guest(gpath);
        if (!node) { ctx->gpr[3] = (uint64_t)(int64_t)CELL_FS_ENOENT; return; }
        uint32_t mode = node->is_dir ? (CELL_FS_S_IFDIR | 0x1FF) : (CELL_FS_S_IFREG | 0x1B6);
        if (sb) write_stat(sb, mode, node->size);
        ctx->gpr[3] = CELL_OK;
        return;
    }
    host_path(hpath, sizeof hpath, gpath);
    struct stat st;
    if (stat(hpath, &st) != 0) {
        uint64_t syn_size = 0;
        if (fs_lookup_synthetic_flash_file(gpath, &syn_size)) {
            if (sb) write_stat(sb, CELL_FS_S_IFREG | 0x1B6, syn_size);
            ctx->gpr[3] = CELL_OK;
            return;
        }
        if (getenv("PS3_FSLOG")) fprintf(stderr, "[fs] stat '%s' -> ENOENT\n", gpath);
        ctx->gpr[3] = (uint64_t)(int64_t)CELL_FS_ENOENT; return;
    }
    if (getenv("PS3_FSLOG")) fprintf(stderr, "[fs] stat '%s' -> OK (size=%lld)\n", gpath, (long long)st.st_size);
    uint32_t mode = (st.st_mode & S_IFDIR) ? (CELL_FS_S_IFDIR | 0x1FF)
                                           : (CELL_FS_S_IFREG | 0x1B6);
    if (sb) write_stat(sb, mode, (uint64_t)st.st_size);
    if (getenv("PS3_FSLOG") && strstr(gpath,".toc")) fprintf(stderr,"[FSDBG] cellFsStat('%s') -> size=0x%llX\n",gpath,(unsigned long long)st.st_size);
    ctx->gpr[3] = CELL_OK;
}

static void cellFsFstat(ppu_context* ctx)
{
    int fd      = (int)(uint32_t)ctx->gpr[3];
    uint32_t sb = (uint32_t)ctx->gpr[4];
    if (fd < 0 || fd >= FS_MAX || !g_files[fd]) { ctx->gpr[3] = (uint64_t)(int64_t)CELL_FS_EIO; return; }
    if (g_mem_fd[fd].active) {
        if (sb) write_stat(sb, CELL_FS_S_IFREG | 0x1B6, g_mem_fd[fd].size);
        ctx->gpr[3] = CELL_OK;
        return;
    }
    if (g_iso_fd[fd].active) {
        if (sb) write_stat(sb, CELL_FS_S_IFREG | 0x1B6, g_iso_fd[fd].size);
        ctx->gpr[3] = CELL_OK;
        return;
    }
    if (getenv("FS_CALLER")) { char w[64]="?"; ppu_guest_caller(w,sizeof w);
        fprintf(stderr, "[fs] fstat fd=%d  (by %s)\n", fd, w); }
#ifdef _WIN32
    int64_t cur = _ftelli64(g_files[fd]);
    _fseeki64(g_files[fd], 0, SEEK_END);
    int64_t sz = _ftelli64(g_files[fd]);
    _fseeki64(g_files[fd], cur, SEEK_SET);
#else
    int64_t cur = (int64_t)ftello(g_files[fd]);
    fseeko(g_files[fd], 0, SEEK_END);
    int64_t sz = (int64_t)ftello(g_files[fd]);
    fseeko(g_files[fd], (off_t)cur, SEEK_SET);
#endif
    /* FS_FSTAT_CAP=<bytes>: DIAGNOSTIC. Report a smaller size than the file
     * has. You Don't Know Jack reads a 100 KB archive whole but only probes
     * (open/fstat/close) its 500 KB and 2.4 MB ones; if that branch is driven
     * by the size it just asked for, capping it makes the title take the read
     * path. Answers whether the split is size-based -- nothing more. */
    { const char* cap = getenv("FS_FSTAT_CAP");
      const char* only = getenv("FS_FSTAT_CAP_PATH");
      if (cap && only && *only && !(g_fd_path[fd][0] && strstr(g_fd_path[fd], only))) cap = 0;
      if (cap) { long c = strtol(cap, 0, 0);
          if (c > 0 && sz > c) {
              fprintf(stderr, "[fs] fstat fd=%d size %ld -> capped %ld (FS_FSTAT_CAP)\n", fd, sz, c);
              sz = c; } } }
    if (sb) write_stat(sb, CELL_FS_S_IFREG | 0x1B6, (uint64_t)sz);
    if (getenv("PS3_FSLOG")) { static int _n=0; if((_n < 12 && _n++ < 12)) fprintf(stderr,"[FSDBG] cellFsFstat(fd=%d) -> size=0x%lX\n",fd,sz); }
    ctx->gpr[3] = CELL_OK;
}

static void cellFsOpendir(ppu_context* ctx)
{
    char gpath[1024], hpath[1100];
    guest_strcpy(gpath, (uint32_t)ctx->gpr[3], sizeof gpath);
    uint32_t fd_ptr = (uint32_t)ctx->gpr[4];
    if (iso_vfs_init() && (strncmp(gpath, "/dev_bdvd", 9) == 0 || strncmp(gpath, "/app_home", 9) == 0)) {
        const IsoNode* node = iso_lookup_guest(gpath);
        if (!node || !node->is_dir) { ctx->gpr[3] = (uint64_t)(int64_t)CELL_FS_ENOENT; return; }
        int fd = fd_alloc_iso_dir();
        if (fd < 0) { ctx->gpr[3] = (uint64_t)(int64_t)CELL_FS_EIO; return; }
        g_iso_dir[fd].entries.clear();
        g_iso_dir[fd].idx = 0;
        for (const auto& ck : node->children) {
            auto it = g_iso_nodes.find(ck);
            if (it != g_iso_nodes.end())
                g_iso_dir[fd].entries.push_back({ it->second.name, it->second.is_dir });
        }
        if (fd_ptr) vm_write32(fd_ptr, (uint32_t)fd);
        ctx->gpr[3] = CELL_OK;
        return;
    }
    host_path(hpath, sizeof hpath, gpath);
    DIR* d = opendir(hpath);
    if (getenv("PS3_FSLOG")) fprintf(stderr, "[fs] opendir '%s' -> %s\n", gpath, d ? "OK" : "ENOENT");
    if (!d) { ctx->gpr[3] = (uint64_t)(int64_t)CELL_FS_ENOENT; return; }
    int fd = fd_alloc_dir(d);
    if (fd < 0) { closedir(d); ctx->gpr[3] = (uint64_t)(int64_t)CELL_FS_EIO; return; }
    strncpy(g_dir_path[fd], hpath, sizeof g_dir_path[fd] - 1);
    if (fd_ptr) vm_write32(fd_ptr, (uint32_t)fd);
    ctx->gpr[3] = CELL_OK;
}

/* CellFsDirent: d_type(1) d_namlen(1) d_name[256]; total 0x102. */
static void cellFsReaddir(ppu_context* ctx)
{
    int fd          = (int)(uint32_t)ctx->gpr[3];
    uint32_t dirent = (uint32_t)ctx->gpr[4];
    uint32_t nread_ptr = (uint32_t)ctx->gpr[5];
    if (fd >= 0 && fd < FS_MAX && g_iso_dir[fd].active) {
        if (g_iso_dir[fd].idx >= g_iso_dir[fd].entries.size()) {
            if (nread_ptr) vm_write64(nread_ptr, 0);
            ctx->gpr[3] = CELL_OK;
            return;
        }
        const auto& ent = g_iso_dir[fd].entries[g_iso_dir[fd].idx++];
        uint8_t type = ent.second ? CELL_FS_TYPE_DIR : CELL_FS_TYPE_REG;
        size_t nl = ent.first.size(); if (nl > 255) nl = 255;
        vm_base[dirent + 0] = type;
        vm_base[dirent + 1] = (uint8_t)nl;
        for (size_t i = 0; i < nl; i++) vm_base[dirent + 2 + i] = (uint8_t)ent.first[i];
        vm_base[dirent + 2 + nl] = 0;
        if (nread_ptr) vm_write64(nread_ptr, 0x102);
        ctx->gpr[3] = CELL_OK;
        return;
    }
    if (fd < 0 || fd >= FS_MAX || !g_dirs[fd]) { ctx->gpr[3] = (uint64_t)(int64_t)CELL_FS_EIO; return; }
    struct dirent* e = readdir(g_dirs[fd]);
    if (!e) { if (nread_ptr) vm_write64(nread_ptr, 0); ctx->gpr[3] = CELL_OK; return; }
    char full[1300]; struct stat st;
    snprintf(full, sizeof full, "%s/%s", g_dir_path[fd], e->d_name);
    uint8_t type = (stat(full, &st) == 0 && (st.st_mode & S_IFDIR))
                   ? CELL_FS_TYPE_DIR : CELL_FS_TYPE_REG;
    size_t nl = strlen(e->d_name); if (nl > 255) nl = 255;
    vm_base[dirent + 0] = type;
    vm_base[dirent + 1] = (uint8_t)nl;
    for (size_t i = 0; i < nl; i++) vm_base[dirent + 2 + i] = (uint8_t)e->d_name[i];
    vm_base[dirent + 2 + nl] = 0;
    if (nread_ptr) vm_write64(nread_ptr, 0x102);
    ctx->gpr[3] = CELL_OK;
}

static void cellFsClosedir(ppu_context* ctx)
{
    int fd = (int)(uint32_t)ctx->gpr[3];
    if (fd >= 0 && fd < FS_MAX && g_iso_dir[fd].active) {
        g_iso_dir[fd].entries.clear();
        g_iso_dir[fd].idx = 0;
        g_iso_dir[fd].active = false;
        ctx->gpr[3] = CELL_OK;
        return;
    }
    if (fd >= 0 && fd < FS_MAX && g_dirs[fd]) { closedir(g_dirs[fd]); g_dirs[fd] = nullptr; }
    ctx->gpr[3] = CELL_OK;
}

#ifdef _WIN32
#include <direct.h>
#define HOST_MKDIR(p) _mkdir(p)
#else
#define HOST_MKDIR(p) mkdir((p), 0777)
#endif

/* Create `path` and any missing parent dirs on the host. Returns 0 on
 * success or if the directory already exists. */
static int host_mkdir_p(const char* path)
{
    char tmp[1100];
    snprintf(tmp, sizeof tmp, "%s", path);
    size_t len = strlen(tmp);
    while (len > 1 && (tmp[len-1] == '/' || tmp[len-1] == '\\')) tmp[--len] = 0;
    for (char* p = tmp + 1; *p; p++) {
        if (*p == '/' || *p == '\\') { char c = *p; *p = 0; HOST_MKDIR(tmp); *p = c; }
    }
    int r = HOST_MKDIR(tmp);
    if (r != 0) { struct stat st; if (stat(tmp, &st) == 0 && (st.st_mode & S_IFDIR)) r = 0; }
    return r;
}

/* cellFsMkdir(path, mode): create the guest directory on the host. A no-op stub
 * here silently breaks games that create then poll a dir (e.g. LBP's boot waits
 * for /dev_hdd0/game/<title>/USRDIR to appear). Create parents too. */
static void cellFsMkdir(ppu_context* ctx)
{
    char gpath[1024], hpath[1100];
    guest_strcpy(gpath, (uint32_t)ctx->gpr[3], sizeof gpath);
    host_path(hpath, sizeof hpath, gpath);
    int r = host_mkdir_p(hpath);
    if (getenv("PS3_FSLOG")) fprintf(stderr, "[fs] mkdir '%s' -> '%s' (%s)\n", gpath, hpath, r == 0 ? "OK" : "FAIL");
    ctx->gpr[3] = CELL_OK;   /* existing dir is benign for boot */
}
static void cellFsRmdir(ppu_context* ctx)  { ctx->gpr[3] = CELL_OK; }
static void cellFsUnlink(ppu_context* ctx) { ctx->gpr[3] = CELL_OK; }
static void cellFsFsync(ppu_context* ctx)
{
    int fd = (int)(uint32_t)ctx->gpr[3];
    if (fd >= 0 && fd < FS_MAX && g_files[fd]) fflush(g_files[fd]);
    ctx->gpr[3] = CELL_OK;
}
/* File-area preallocation (LBP cache warm-up spams this): host filesystems
 * grow files on write, so accepting is correct -- no preallocation needed. */
static void cellFsAllocateFileAreaWithoutZeroFill(ppu_context* ctx) { ctx->gpr[3] = CELL_OK; }

/* ---- cellFs AIO -----------------------------------------------------------
 *
 * Scott Pilgrim loads everything through cellFsAioRead: it opens gamedata.fat
 * with cellFsOpen and then never calls cellFsRead again. With the AIO NIDs
 * unresolved, its loader thread submitted requests that nothing ever completed
 * and the whole boot parked -- one open, no reads, and the main thread spinning.
 *
 * CellFsAio, big-endian, 0x28 bytes:
 *   0x00 u32 fd    0x08 u64 offset    0x10 u32 buf    0x18 u64 size    0x20 u64 user_data
 *
 * The completion callback is (CellFsAio* aio, s32 error, s32 id, u64 size).
 *
 * ponytail: the read runs synchronously and the callback fires before the
 * submit call returns. A title that submits, THEN arms the thing the callback
 * signals, would miss it -- move completion to a worker thread if one shows up.
 */
#ifdef _WIN32
#  define HOST_FSEEK64(f,off) _fseeki64((f), (__int64)(off), SEEK_SET)
#else
#  define HOST_FSEEK64(f,off) fseeko((f), (off_t)(off), SEEK_SET)
#endif

static uint32_t guest_be32(uint32_t a)
{
    if (ppu_vm_size && (uint64_t)a + 4 > ppu_vm_size) return 0;
    return ((uint32_t)vm_base[a] << 24) | ((uint32_t)vm_base[a+1] << 16) |
           ((uint32_t)vm_base[a+2] << 8) | (uint32_t)vm_base[a+3];
}
static uint64_t guest_be64(uint32_t a)
{
    return ((uint64_t)guest_be32(a) << 32) | guest_be32(a + 4);
}

static void cellFsAioInit(ppu_context* ctx)   { ctx->gpr[3] = CELL_OK; }
static void cellFsAioFinish(ppu_context* ctx) { ctx->gpr[3] = CELL_OK; }
/* Nothing is ever outstanding, so a cancel has nothing to find. Real cellFs
 * answers CELL_FS_ENOENT for an unknown id and callers treat that as "already
 * done", which is exactly true here. */
static void cellFsAioCancel(ppu_context* ctx) { ctx->gpr[3] = CELL_OK; }

static void cellFsAioRead(ppu_context* ctx)
{
    uint32_t aio    = (uint32_t)ctx->gpr[3];
    uint32_t id_ptr = (uint32_t)ctx->gpr[4];
    uint32_t cb_opd = (uint32_t)ctx->gpr[5];

    int      fd     = (int)guest_be32(aio + 0x00);
    uint64_t offset = guest_be64(aio + 0x08);
    uint32_t buf    = guest_be32(aio + 0x10);
    uint64_t size   = guest_be64(aio + 0x18);

    static int32_t s_next_id = 1;
    int32_t id = s_next_id++;
    if (id_ptr) vm_write32(id_ptr, (uint32_t)id);

    size_t n = 0;
    int32_t err = CELL_FS_ENOENT;
    if (fd >= 0 && fd < FS_MAX && g_files[fd]) {
        if (ppu_vm_size && (uint64_t)buf + size > ppu_vm_size) size = ppu_vm_size - buf;
        fs_prefault(buf, size);
        /* AIO reads are absolute -- they do not disturb the fd's own file
         * position, and the guest interleaves them freely across threads. */
        const unsigned long long _hz0 = hz_tsc();   /* v225A */
        if (HOST_FSEEK64(g_files[fd], offset) == 0)
            n = fread(vm_base + buf, 1, (size_t)size, g_files[fd]);
        { const long long _hzd = (long long)(hz_tsc() - _hz0); hz_add(HZ_FS_TSC, _hzd); hz_add(HZ_FS_N, 1); hz_add(HZ_FS_BYTES, (long long)n);
          if (ps3_hz_is_main()) { hz_add(HZ_FS_MAIN_TSC, _hzd); hz_add(HZ_FS_MAIN_N, 1); } }
        err = CELL_OK;
    }
    if (getenv("PS3_FSLOG"))
        fprintf(stderr, "[fs] aio read id=%d fd=%d off=%llu size=%llu -> %zu\n",
                id, fd, (unsigned long long)offset, (unsigned long long)size, n);

    ctx->gpr[3] = CELL_OK;
    if (cb_opd) ps3_invoke_guest(cb_opd, aio, (uint64_t)(int64_t)err,
                                 (uint64_t)(int64_t)id, (uint64_t)n, 0, 0, 0, 0);
}

extern "C" void ppu_fs_register(void)
{
    ps3_hle_register_ctx(ps3_compute_nid("cellFsOpen"),     "cellFsOpen",     cellFsOpen);
    /* Register by the literal import NID: LBP imports 0xB1840B53 for
     * cellFsSdataOpen, which ps3_compute_nid("cellFsSdataOpen") does NOT match
     * (the real exported symbol name differs from the friendly name). */
    ps3_hle_register_ctx(0xB1840B53u, "cellFsSdataOpen", cellFsSdataOpen);
    ps3_hle_register_ctx(ps3_compute_nid("cellFsClose"),    "cellFsClose",    cellFsClose);
    ps3_hle_register_ctx(ps3_compute_nid("cellFsRead"),     "cellFsRead",     cellFsRead);
    ps3_hle_register_ctx(ps3_compute_nid("cellFsWrite"),    "cellFsWrite",    cellFsWrite);
    ps3_hle_register_ctx(ps3_compute_nid("cellFsLseek"),    "cellFsLseek",    cellFsLseek);
    ps3_hle_register_ctx(ps3_compute_nid("cellFsFGetBlockSize"), "cellFsFGetBlockSize", cellFsFGetBlockSize);
    ps3_hle_register_ctx(ps3_compute_nid("cellFsGetBlockSize"),  "cellFsGetBlockSize",  cellFsGetBlockSize);
    ps3_hle_register_ctx(ps3_compute_nid("cellFsStat"),     "cellFsStat",     cellFsStat);
    ps3_hle_register_ctx(ps3_compute_nid("cellFsFstat"),    "cellFsFstat",    cellFsFstat);
    ps3_hle_register_ctx(ps3_compute_nid("cellFsOpendir"),  "cellFsOpendir",  cellFsOpendir);
    ps3_hle_register_ctx(ps3_compute_nid("cellFsReaddir"),  "cellFsReaddir",  cellFsReaddir);
    ps3_hle_register_ctx(ps3_compute_nid("cellFsClosedir"), "cellFsClosedir", cellFsClosedir);
    ps3_hle_register_ctx(ps3_compute_nid("cellFsMkdir"),    "cellFsMkdir",    cellFsMkdir);
    ps3_hle_register_ctx(ps3_compute_nid("cellFsRmdir"),    "cellFsRmdir",    cellFsRmdir);
    ps3_hle_register_ctx(ps3_compute_nid("cellFsUnlink"),   "cellFsUnlink",   cellFsUnlink);
    ps3_hle_register_ctx(ps3_compute_nid("cellFsFsync"),    "cellFsFsync",    cellFsFsync);
    ps3_hle_register_ctx(ps3_compute_nid("cellFsAllocateFileAreaWithoutZeroFill"),
                         "cellFsAllocateFileAreaWithoutZeroFill", cellFsAllocateFileAreaWithoutZeroFill);
    /* AIO by literal import NID -- ps3_compute_nid() of the friendly name does
     * not match the exported symbols. */
    ps3_hle_register_ctx(0xDB869F20u, "cellFsAioInit",   cellFsAioInit);
    ps3_hle_register_ctx(0x9F951810u, "cellFsAioFinish", cellFsAioFinish);
    ps3_hle_register_ctx(0xC1C507E7u, "cellFsAioRead",   cellFsAioRead);
    ps3_hle_register_ctx(0x7F13FC8Cu, "cellFsAioCancel", cellFsAioCancel);
}
