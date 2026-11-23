#include <gtk/gtk.h>
#include <stdio.h>
#include <drm_fourcc.h>
int main(void) {
    gtk_init();
    GdkDisplay *display = gdk_display_get_default();
    if (!display) { fprintf(stderr, "no GDK display\n"); return 2; }
    GdkDmabufFormats *formats = gdk_display_get_dmabuf_formats(display);
    if (!formats) { puts("GDK DMA-BUF formats unavailable"); return 3; }
    gsize n = gdk_dmabuf_formats_get_n_formats(formats);
    printf("GDK X11 DMA-BUF formats: %zu\n", (size_t)n);
    for (gsize i = 0; i < n; ++i) {
        guint32 fourcc;
        guint64 modifier;
        gdk_dmabuf_formats_get_format(formats, i, &fourcc, &modifier);
        if ((fourcc == DRM_FORMAT_XRGB8888 || fourcc == DRM_FORMAT_XBGR8888 ||
             fourcc == DRM_FORMAT_ARGB8888 || fourcc == DRM_FORMAT_ABGR8888) &&
            (modifier == DRM_FORMAT_MOD_LINEAR || modifier == DRM_FORMAT_MOD_INVALID))
            printf("fourcc=0x%08x modifier=0x%016llx\n", fourcc, (unsigned long long)modifier);
    }
    return n > 0 ? 0 : 4;
}
