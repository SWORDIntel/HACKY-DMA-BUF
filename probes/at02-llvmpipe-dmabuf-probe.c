/* Bounded t420-only llvmpipe DMA-BUF -> GTK4/X11 diagnostic; not product code. */
#include <vulkan/vulkan.h>
#include <gtk/gtk.h>
#include <linux/dma-buf.h>
#include <sys/ioctl.h>
#include <drm/drm_fourcc.h>
#include <errno.h>
#include <inttypes.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/stat.h>
#include <sys/types.h>
#include <unistd.h>

#define W 16
#define H 16
#define HANDLE VK_EXTERNAL_MEMORY_HANDLE_TYPE_DMA_BUF_BIT_EXT
#define CHECK(op) do { VkResult r_ = (op); if (r_ != VK_SUCCESS) { fprintf(stderr, "%s failed: VkResult=%d\n", #op, r_); goto done; } } while (0)

static void destroyed(gpointer data) { ++*(unsigned *)data; }
static int has_ext(VkPhysicalDevice pd, const char *name) {
    uint32_t n = 0;
    if (vkEnumerateDeviceExtensionProperties(pd, NULL, &n, NULL) != VK_SUCCESS) return 0;
    VkExtensionProperties *e = calloc(n, sizeof *e);
    if (!e) return 0;
    int found = 0;
    if (vkEnumerateDeviceExtensionProperties(pd, NULL, &n, e) == VK_SUCCESS)
        for (uint32_t i = 0; i < n; ++i) if (!strcmp(name, e[i].extensionName)) found = 1;
    free(e);
    return found;
}
int main(void) {
    const uint64_t linear = DRM_FORMAT_MOD_LINEAR;
    const char *extensions[] = { VK_EXT_EXTERNAL_MEMORY_DMA_BUF_EXTENSION_NAME,
        VK_EXT_IMAGE_DRM_FORMAT_MODIFIER_EXTENSION_NAME, VK_KHR_EXTERNAL_MEMORY_FD_EXTENSION_NAME };
    VkInstance instance = VK_NULL_HANDLE;
    VkDevice device = VK_NULL_HANDLE;
    VkImage image = VK_NULL_HANDLE;
    VkDeviceMemory memory = VK_NULL_HANDLE;
    VkCommandPool pool = VK_NULL_HANDLE;
    VkFence fence = VK_NULL_HANDLE;
    VkPhysicalDevice pd = VK_NULL_HANDLE;
    VkQueue queue = VK_NULL_HANDLE;
    GdkDisplay *display = NULL;
    GdkDmabufTextureBuilder *builder = NULL;
    GdkTexture *texture = NULL;
    GError *error = NULL;
    unsigned destroy_calls = 0;
    int fd = -1, ok = 0;
    uint32_t qfamily = UINT32_MAX;

    gtk_init();
    display = gdk_display_get_default();
    if (!display) { fprintf(stderr, "GTK default display unavailable (DISPLAY=:0/X11 authorization)\n"); goto done; }
    printf("GDK display type=%s name=%s\n", G_OBJECT_TYPE_NAME(display), gdk_display_get_name(display));
    if (strcmp(G_OBJECT_TYPE_NAME(display), "GdkX11Display")) {
        fprintf(stderr, "GDK did not open an X11 display\n"); goto done;
    }
    GdkDmabufFormats *formats = gdk_display_get_dmabuf_formats(display);
    int common = formats && gdk_dmabuf_formats_contains(formats, DRM_FORMAT_ARGB8888, linear);
    printf("GTK ARGB8888 + DRM_FORMAT_MOD_LINEAR advertised=%d\n", common);
    if (!common) goto done;

    VkApplicationInfo app = { .sType=VK_STRUCTURE_TYPE_APPLICATION_INFO, .apiVersion=VK_API_VERSION_1_2 };
    VkInstanceCreateInfo ic = { .sType=VK_STRUCTURE_TYPE_INSTANCE_CREATE_INFO, .pApplicationInfo=&app };
    CHECK(vkCreateInstance(&ic, NULL, &instance));
    uint32_t n = 0;
    CHECK(vkEnumeratePhysicalDevices(instance, &n, NULL));
    if (n != 1) { fprintf(stderr, "expected one llvmpipe physical device, got %u\n", n); goto done; }
    CHECK(vkEnumeratePhysicalDevices(instance, &n, &pd));
    VkPhysicalDeviceProperties prop;
    vkGetPhysicalDeviceProperties(pd, &prop);
    printf("Vulkan device=%s vendor=%#x type=%d\n", prop.deviceName, prop.vendorID, prop.deviceType);
    if (prop.vendorID != 0x10005 || prop.deviceType != VK_PHYSICAL_DEVICE_TYPE_CPU ||
        strncmp(prop.deviceName, "llvmpipe", 8)) { fprintf(stderr, "not llvmpipe\n"); goto done; }
    for (unsigned i=0; i<3; ++i) {
        printf("extension %s=%d\n", extensions[i], has_ext(pd, extensions[i]));
        if (!has_ext(pd, extensions[i])) goto done;
    }
    uint32_t nf = 0;
    vkGetPhysicalDeviceQueueFamilyProperties(pd, &nf, NULL);
    VkQueueFamilyProperties *qprops = calloc(nf, sizeof *qprops);
    if (!qprops) goto done;
    vkGetPhysicalDeviceQueueFamilyProperties(pd, &nf, qprops);
    for (uint32_t i=0; i<nf; ++i) if (qprops[i].queueFlags & VK_QUEUE_GRAPHICS_BIT) { qfamily=i; break; }
    free(qprops);
    if (qfamily == UINT32_MAX) { fprintf(stderr, "no graphics queue\n"); goto done; }

    VkDrmFormatModifierPropertiesListEXT mods = { .sType=VK_STRUCTURE_TYPE_DRM_FORMAT_MODIFIER_PROPERTIES_LIST_EXT };
    VkFormatProperties2 fp = { .sType=VK_STRUCTURE_TYPE_FORMAT_PROPERTIES_2, .pNext=&mods };
    vkGetPhysicalDeviceFormatProperties2(pd, VK_FORMAT_B8G8R8A8_UNORM, &fp);
    printf("Vulkan B8G8R8A8 DRM modifier count=%u\n", mods.drmFormatModifierCount);
    if (mods.drmFormatModifierCount > 128) goto done;
    VkDrmFormatModifierPropertiesEXT *properties = calloc(mods.drmFormatModifierCount ? mods.drmFormatModifierCount : 1, sizeof *properties);
    if (!properties) goto done;
    mods.pDrmFormatModifierProperties = properties;
    vkGetPhysicalDeviceFormatProperties2(pd, VK_FORMAT_B8G8R8A8_UNORM, &fp);
    int linear_found=0;
    for (uint32_t i=0; i<mods.drmFormatModifierCount; ++i)
        if (properties[i].drmFormatModifier == linear) {
            printf("Vulkan linear modifier planes=%u features=%#x\n", properties[i].drmFormatModifierPlaneCount,
                properties[i].drmFormatModifierTilingFeatures);
            linear_found = properties[i].drmFormatModifierPlaneCount == 1 &&
                (properties[i].drmFormatModifierTilingFeatures & VK_FORMAT_FEATURE_TRANSFER_DST_BIT);
        }
    free(properties);
    if (!linear_found) { fprintf(stderr, "Vulkan linear single-plane transfer destination unavailable\n"); goto done; }
    VkPhysicalDeviceExternalImageFormatInfo ei = { .sType=VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_EXTERNAL_IMAGE_FORMAT_INFO,
        .handleType=HANDLE };
    VkPhysicalDeviceImageDrmFormatModifierInfoEXT mi = { .sType=VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_IMAGE_DRM_FORMAT_MODIFIER_INFO_EXT,
        .pNext=&ei, .drmFormatModifier=linear, .sharingMode=VK_SHARING_MODE_EXCLUSIVE };
    VkPhysicalDeviceImageFormatInfo2 fi = { .sType=VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_IMAGE_FORMAT_INFO_2,
        .pNext=&mi, .format=VK_FORMAT_B8G8R8A8_UNORM, .type=VK_IMAGE_TYPE_2D,
        .tiling=VK_IMAGE_TILING_DRM_FORMAT_MODIFIER_EXT, .usage=VK_IMAGE_USAGE_TRANSFER_DST_BIT };
    VkExternalImageFormatProperties exprop = { .sType=VK_STRUCTURE_TYPE_EXTERNAL_IMAGE_FORMAT_PROPERTIES };
    VkImageFormatProperties2 ifp = { .sType=VK_STRUCTURE_TYPE_IMAGE_FORMAT_PROPERTIES_2, .pNext=&exprop };
    VkResult query = vkGetPhysicalDeviceImageFormatProperties2(pd, &fi, &ifp);
    printf("vkGetPhysicalDeviceImageFormatProperties2(DMA_BUF,LINEAR)=%d externalFeatures=%#x compatible=%#x\n",
        query, exprop.externalMemoryProperties.externalMemoryFeatures, exprop.externalMemoryProperties.compatibleHandleTypes);
    if (query != VK_SUCCESS || !(exprop.externalMemoryProperties.externalMemoryFeatures & VK_EXTERNAL_MEMORY_FEATURE_EXPORTABLE_BIT)) goto done;

    float priority = 1;
    VkDeviceQueueCreateInfo qc = { .sType=VK_STRUCTURE_TYPE_DEVICE_QUEUE_CREATE_INFO,
        .queueFamilyIndex=qfamily, .queueCount=1, .pQueuePriorities=&priority };
    VkDeviceCreateInfo dc = { .sType=VK_STRUCTURE_TYPE_DEVICE_CREATE_INFO, .queueCreateInfoCount=1,
        .pQueueCreateInfos=&qc, .enabledExtensionCount=3, .ppEnabledExtensionNames=extensions };
    CHECK(vkCreateDevice(pd, &dc, NULL, &device));
    vkGetDeviceQueue(device, qfamily, 0, &queue);
    VkExternalMemoryImageCreateInfo external = { .sType=VK_STRUCTURE_TYPE_EXTERNAL_MEMORY_IMAGE_CREATE_INFO,
        .handleTypes=HANDLE };
    VkImageDrmFormatModifierListCreateInfoEXT imods = { .sType=VK_STRUCTURE_TYPE_IMAGE_DRM_FORMAT_MODIFIER_LIST_CREATE_INFO_EXT,
        .pNext=&external, .drmFormatModifierCount=1, .pDrmFormatModifiers=&linear };
    VkImageCreateInfo img = { .sType=VK_STRUCTURE_TYPE_IMAGE_CREATE_INFO, .pNext=&imods,
        .imageType=VK_IMAGE_TYPE_2D, .format=VK_FORMAT_B8G8R8A8_UNORM,
        .extent={W,H,1}, .mipLevels=1, .arrayLayers=1, .samples=VK_SAMPLE_COUNT_1_BIT,
        .tiling=VK_IMAGE_TILING_DRM_FORMAT_MODIFIER_EXT, .usage=VK_IMAGE_USAGE_TRANSFER_DST_BIT,
        .sharingMode=VK_SHARING_MODE_EXCLUSIVE, .initialLayout=VK_IMAGE_LAYOUT_UNDEFINED };
    CHECK(vkCreateImage(device, &img, NULL, &image));
    PFN_vkGetImageDrmFormatModifierPropertiesEXT getmod = (PFN_vkGetImageDrmFormatModifierPropertiesEXT)
        vkGetDeviceProcAddr(device, "vkGetImageDrmFormatModifierPropertiesEXT");
    PFN_vkGetMemoryFdKHR getfd = (PFN_vkGetMemoryFdKHR)vkGetDeviceProcAddr(device, "vkGetMemoryFdKHR");
    if (!getmod || !getfd) { fprintf(stderr, "missing device function pointer\n"); goto done; }
    VkImageDrmFormatModifierPropertiesEXT actual = { .sType=VK_STRUCTURE_TYPE_IMAGE_DRM_FORMAT_MODIFIER_PROPERTIES_EXT };
    CHECK(getmod(device, image, &actual));
    VkSubresourceLayout layout;
    VkImageSubresource subresource = { .aspectMask=VK_IMAGE_ASPECT_COLOR_BIT };
    vkGetImageSubresourceLayout(device, image, &subresource, &layout);
    printf("actual modifier=%#" PRIx64 " offset=%" PRIu64 " stride=%" PRIu64 "\n",
        actual.drmFormatModifier, (uint64_t)layout.offset, (uint64_t)layout.rowPitch);
    if (actual.drmFormatModifier != linear || layout.rowPitch < W*4 || layout.rowPitch > UINT32_MAX ||
        layout.offset > UINT32_MAX) goto done;
    VkMemoryRequirements req;
    vkGetImageMemoryRequirements(device, image, &req);
    VkPhysicalDeviceMemoryProperties memprops;
    vkGetPhysicalDeviceMemoryProperties(pd, &memprops);
    uint32_t memory_type=UINT32_MAX;
    for (uint32_t i=0; i<memprops.memoryTypeCount; ++i)
        if (req.memoryTypeBits & (1u << i)) { memory_type=i; break; }
    if (memory_type == UINT32_MAX) goto done;
    VkExportMemoryAllocateInfo export = { .sType=VK_STRUCTURE_TYPE_EXPORT_MEMORY_ALLOCATE_INFO, .handleTypes=HANDLE };
    VkMemoryAllocateInfo alloc = { .sType=VK_STRUCTURE_TYPE_MEMORY_ALLOCATE_INFO, .pNext=&export,
        .allocationSize=req.size, .memoryTypeIndex=memory_type };
    CHECK(vkAllocateMemory(device, &alloc, NULL, &memory));
    CHECK(vkBindImageMemory(device, image, memory, 0));
    VkCommandPoolCreateInfo pc = { .sType=VK_STRUCTURE_TYPE_COMMAND_POOL_CREATE_INFO, .queueFamilyIndex=qfamily };
    CHECK(vkCreateCommandPool(device, &pc, NULL, &pool));
    VkCommandBuffer cb;
    VkCommandBufferAllocateInfo ca = { .sType=VK_STRUCTURE_TYPE_COMMAND_BUFFER_ALLOCATE_INFO,
        .commandPool=pool, .level=VK_COMMAND_BUFFER_LEVEL_PRIMARY, .commandBufferCount=1 };
    CHECK(vkAllocateCommandBuffers(device, &ca, &cb));
    VkCommandBufferBeginInfo begin = { .sType=VK_STRUCTURE_TYPE_COMMAND_BUFFER_BEGIN_INFO,
        .flags=VK_COMMAND_BUFFER_USAGE_ONE_TIME_SUBMIT_BIT };
    CHECK(vkBeginCommandBuffer(cb, &begin));
    VkImageMemoryBarrier bar = { .sType=VK_STRUCTURE_TYPE_IMAGE_MEMORY_BARRIER,
        .oldLayout=VK_IMAGE_LAYOUT_UNDEFINED, .newLayout=VK_IMAGE_LAYOUT_TRANSFER_DST_OPTIMAL,
        .dstAccessMask=VK_ACCESS_TRANSFER_WRITE_BIT, .srcQueueFamilyIndex=VK_QUEUE_FAMILY_IGNORED,
        .dstQueueFamilyIndex=VK_QUEUE_FAMILY_IGNORED, .image=image,
        .subresourceRange={VK_IMAGE_ASPECT_COLOR_BIT,0,1,0,1} };
    vkCmdPipelineBarrier(cb, VK_PIPELINE_STAGE_TOP_OF_PIPE_BIT, VK_PIPELINE_STAGE_TRANSFER_BIT,
        0, 0,NULL, 0,NULL, 1,&bar);
    VkClearColorValue color = { .float32={0.25f,0.5f,0.75f,1.f} };
    VkImageSubresourceRange range = {VK_IMAGE_ASPECT_COLOR_BIT,0,1,0,1};
    vkCmdClearColorImage(cb, image, VK_IMAGE_LAYOUT_TRANSFER_DST_OPTIMAL, &color, 1, &range);
    bar.oldLayout=VK_IMAGE_LAYOUT_TRANSFER_DST_OPTIMAL;
    bar.newLayout=VK_IMAGE_LAYOUT_GENERAL;
    bar.srcAccessMask=VK_ACCESS_TRANSFER_WRITE_BIT;
    bar.dstAccessMask=VK_ACCESS_MEMORY_READ_BIT;
    vkCmdPipelineBarrier(cb, VK_PIPELINE_STAGE_TRANSFER_BIT, VK_PIPELINE_STAGE_ALL_COMMANDS_BIT,
        0, 0,NULL, 0,NULL, 1,&bar);
    CHECK(vkEndCommandBuffer(cb));
    VkSubmitInfo submit = { .sType=VK_STRUCTURE_TYPE_SUBMIT_INFO, .commandBufferCount=1, .pCommandBuffers=&cb };
    VkFenceCreateInfo fc = { .sType=VK_STRUCTURE_TYPE_FENCE_CREATE_INFO };
    CHECK(vkCreateFence(device, &fc, NULL, &fence));
    CHECK(vkQueueSubmit(queue, 1, &submit, fence));
    CHECK(vkWaitForFences(device, 1, &fence, VK_TRUE, 5000000000ull));
    puts("producer vkWaitForFences signaled before import");

    VkMemoryGetFdInfoKHR fdi = { .sType=VK_STRUCTURE_TYPE_MEMORY_GET_FD_INFO_KHR, .memory=memory, .handleType=HANDLE };
    CHECK(getfd(device, &fdi, &fd));
    struct stat st;
    if (fstat(fd, &st)) { fprintf(stderr, "fstat exported fd: %s\n", strerror(errno)); goto done; }
    printf("vkGetMemoryFdKHR(DMA_BUF) fd=%d size=%jd stat-mode=%#o\n", fd, (intmax_t)st.st_size, st.st_mode);
        char procfd[64], link[128];
        snprintf(procfd, sizeof(procfd), "/proc/self/fd/%d", fd);
        ssize_t linklen=readlink(procfd, link, sizeof(link)-1);
        if (linklen >= 0) { link[linklen]=0; printf("exported fd link=%s\n", link); }
        struct dma_buf_sync sync = { .flags=DMA_BUF_SYNC_START | DMA_BUF_SYNC_READ };
        if (ioctl(fd, DMA_BUF_IOCTL_SYNC, &sync)) {
            fprintf(stderr, "DMA_BUF_IOCTL_SYNC(START) failed errno=%d (%s): not kernel-confirmed DMA-BUF\n", errno, strerror(errno));
            goto done;
        }
        sync.flags=DMA_BUF_SYNC_END | DMA_BUF_SYNC_READ;
        if (ioctl(fd, DMA_BUF_IOCTL_SYNC, &sync)) {
            fprintf(stderr, "DMA_BUF_IOCTL_SYNC(END) failed errno=%d (%s)\n", errno, strerror(errno));
            goto done;
        }
        puts("DMA_BUF_IOCTL_SYNC START/END succeeded (kernel DMA-BUF fd)");
    if (layout.offset + layout.rowPitch*(H-1) + W*4 > (uint64_t)st.st_size) {
        fprintf(stderr, "plane exceeds exported fd size\n"); goto done;
    }
    builder=gdk_dmabuf_texture_builder_new();
    gdk_dmabuf_texture_builder_set_display(builder, display);
    gdk_dmabuf_texture_builder_set_width(builder,W);
    gdk_dmabuf_texture_builder_set_height(builder,H);
    gdk_dmabuf_texture_builder_set_fourcc(builder,DRM_FORMAT_ARGB8888);
    gdk_dmabuf_texture_builder_set_modifier(builder,actual.drmFormatModifier);
    gdk_dmabuf_texture_builder_set_n_planes(builder,1);
    gdk_dmabuf_texture_builder_set_fd(builder,0,fd);
    gdk_dmabuf_texture_builder_set_stride(builder,0,(unsigned)layout.rowPitch);
    gdk_dmabuf_texture_builder_set_offset(builder,0,(unsigned)layout.offset);
    texture=gdk_dmabuf_texture_builder_build(builder,destroyed,&destroy_calls,&error);
    if (!texture) { fprintf(stderr, "GDK builder failed: %s\n", error ? error->message : "unknown error"); goto done; }
    printf("GDK imported texture: %ux%u\n", gdk_texture_get_width(texture), gdk_texture_get_height(texture));
        guchar pixels[W*H*4] = {0};
        gdk_texture_download(texture, pixels, W*4);
        printf("GDK readback BGRA first pixel=%u,%u,%u,%u\n", pixels[0],pixels[1],pixels[2],pixels[3]);
        if (pixels[0] < 189 || pixels[0] > 193 || pixels[1] < 126 || pixels[1] > 130 ||
            pixels[2] < 62 || pixels[2] > 66 || pixels[3] != 255) {
            fprintf(stderr, "GDK readback mismatch; builder success alone is not confirmed pixel import\n");
            goto done;
        }
        puts("GDK readback matches Vulkan clear color");
        ok=1;
done:
    if (texture) { g_object_unref(texture); texture=NULL; }
    printf("GDK texture destroy callback calls=%u\n", destroy_calls);
    if (builder) g_object_unref(builder);
    if (fd>=0) { close(fd); puts("closed exported DMA-BUF fd"); }
    if (error) g_error_free(error);
    if (fence) vkDestroyFence(device,fence,NULL);
    if (pool) vkDestroyCommandPool(device,pool,NULL);
    if (image) vkDestroyImage(device,image,NULL);
    if (memory) vkFreeMemory(device,memory,NULL);
    if (device) vkDestroyDevice(device,NULL);
    if (instance) vkDestroyInstance(instance,NULL);
    if (display) gdk_display_close(display);
    return ok ? 0 : 1;
}
