#include "libraw/libraw.h"
extern "C" void loupers_raw_config(libraw_data_t *raw, int half) {
    auto &p = raw->params;
    p.use_camera_wb = 1;
    p.use_auto_wb = 0;
    p.no_auto_bright = 1;
    p.output_bps = 8;
    p.output_color = 1;
    p.half_size = half;
}
