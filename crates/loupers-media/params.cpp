#include "libraw/libraw.h"

extern "C" void loupers_raw_config(libraw_data_t *raw, int half) noexcept {
    if (!raw) return;
    auto &p = raw->params;
    p.use_camera_wb = 1;
    p.use_auto_wb = 0;
    p.no_auto_bright = 1;
    p.output_bps = 8;
    p.output_color = 1;
    p.half_size = half;
}

extern "C" int loupers_raw_format(libraw_data_t *raw, int *w, int *h, int *colors, int *bps) noexcept {
    if (!raw || !w || !h || !colors || !bps) return LIBRAW_UNSPECIFIED_ERROR;
    try {
        auto *ip = static_cast<LibRaw *>(raw->parent_class);
        if (!ip) return LIBRAW_UNSPECIFIED_ERROR;
        ip->get_mem_image_format(w, h, colors, bps);
        return LIBRAW_SUCCESS;
    } catch (...) {
        return LIBRAW_UNSPECIFIED_ERROR;
    }
}

extern "C" int loupers_raw_copy_rgb(libraw_data_t *raw, void *dst, int stride) noexcept {
    if (!raw || !dst || stride <= 0) return LIBRAW_UNSPECIFIED_ERROR;
    try {
        auto *ip = static_cast<LibRaw *>(raw->parent_class);
        if (!ip) return LIBRAW_UNSPECIFIED_ERROR;
        return ip->copy_mem_image(dst, stride, 0);
    } catch (...) {
        return LIBRAW_UNSPECIFIED_ERROR;
    }
}
