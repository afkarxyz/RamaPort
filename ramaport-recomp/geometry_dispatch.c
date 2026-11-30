#include "spu_context.h"

void cars3_job0_edgegeom_spu_func_00000000_baseline(spu_context*);
void cars3_job0_edgegeom_spu_func_00000000_avx2(spu_context*);
void cars3_job0_edgegeom_spu_recomp_register_baseline(void);
void cars3_job0_edgegeom_spu_recomp_register_avx2(void);

static void (*run_geometry)(spu_context*) = cars3_job0_edgegeom_spu_func_00000000_baseline;

void cars3_job0_edgegeom_spu_recomp_register(void)
{
    __builtin_cpu_init();
    if (__builtin_cpu_supports("avx2") && __builtin_cpu_supports("fma")) {
        run_geometry = cars3_job0_edgegeom_spu_func_00000000_avx2;
        cars3_job0_edgegeom_spu_recomp_register_avx2();
    } else {
        cars3_job0_edgegeom_spu_recomp_register_baseline();
    }
}

void cars3_job0_edgegeom_spu_func_00000000(spu_context* ctx)
{
    run_geometry(ctx);
}
