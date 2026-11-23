/* Bounded by the caller's timeout; wait for an actual painted terminal region. */
#include <X11/Xlib.h>
#include <X11/Xutil.h>
#include <X11/extensions/Xdamage.h>
#include <stdio.h>
#include <stdlib.h>

static int painted(Display *display, Window window) {
    XWindowAttributes attr;
    if (!XGetWindowAttributes(display, window, &attr) || attr.width < 50 || attr.height < 150)
        return 0;
    XImage *image = XGetImage(display, window, 0, 0, (unsigned)attr.width,
                              (unsigned)attr.height, AllPlanes, ZPixmap);
    if (!image)
        return 0;
    const int sample_y = attr.height > 360 ? 350 : attr.height - 30;
    const unsigned long background = XGetPixel(image, attr.width / 2, sample_y);
    int different = 0;
    for (int y = 95; y < attr.height - 20 && y < 260 && different < 12; y += 2)
        for (int x = 8; x < attr.width - 10 && different < 12; x += 2)
            different += XGetPixel(image, x, y) != background;
    XDestroyImage(image);
    return different >= 12;
}

int main(int argc, char **argv) {
    if (argc != 2) return 2;
    char *end = NULL;
    Window window = (Window)strtoul(argv[1], &end, 10);
    if (!window || !end || *end) return 2;
    Display *display = XOpenDisplay(NULL);
    if (!display) return 3;
    int event_base, error_base;
    if (!XDamageQueryExtension(display, &event_base, &error_base)) return 4;
    Damage damage = XDamageCreate(display, window, XDamageReportNonEmpty);
    XSync(display, False);
    if (!painted(display, window)) {
        for (;;) {
            XEvent event;
            XNextEvent(display, &event);
            if (event.type != event_base + XDamageNotify) continue;
            XDamageSubtract(display, damage, None, None);
            XSync(display, False);
            if (painted(display, window)) break;
        }
    }
    puts("XDamage observed terminal-region content");
    XDamageDestroy(display, damage);
    XCloseDisplay(display);
    return 0;
}
