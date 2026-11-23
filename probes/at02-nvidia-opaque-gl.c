/* t420 standalone interop diagnostic; no production ABI or driver changes. */
#include <gtk/gtk.h>
#include <epoxy/gl.h>
#include <vulkan/vulkan.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>
#define W 16
#define V(call) do { VkResult r=(call); if(r!=VK_SUCCESS){fprintf(stderr,"%s: %d\n",#call,r);return 1;} } while(0)
#define G() do { GLenum e=glGetError();if(e!=GL_NO_ERROR){fprintf(stderr,"GL error line %d: 0x%x\n",__LINE__,e);return 1;} } while(0)
static void released(void *p){++*(unsigned*)p;}
int main(void) {
 setvbuf(stdout,NULL,_IONBF,0);
 if(!gtk_init_check())return 2;
 GError *error=NULL;
 GdkGLContext *ctx=gdk_display_create_gl_context(gdk_display_get_default(),&error);
 if(!ctx || !gdk_gl_context_realize(ctx,&error)){fprintf(stderr,"context: %s\n",error?error->message:"null");return 2;}
 gdk_gl_context_make_current(ctx);
 printf("GL vendor=%s renderer=%s\n",glGetString(GL_VENDOR),glGetString(GL_RENDERER));
 if(!epoxy_has_gl_extension("GL_EXT_memory_object_fd") || !epoxy_has_gl_extension("GL_EXT_semaphore_fd"))return 3;
 VkApplicationInfo app={.sType=VK_STRUCTURE_TYPE_APPLICATION_INFO,.apiVersion=VK_API_VERSION_1_1};
 VkInstanceCreateInfo ic={.sType=VK_STRUCTURE_TYPE_INSTANCE_CREATE_INFO,.pApplicationInfo=&app};
 VkInstance instance; V(vkCreateInstance(&ic,NULL,&instance));
 uint32_t n=0;V(vkEnumeratePhysicalDevices(instance,&n,NULL));if(n!=1)return 4;
 VkPhysicalDevice pd;V(vkEnumeratePhysicalDevices(instance,&n,&pd));
 VkPhysicalDeviceIDProperties ids={.sType=VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_ID_PROPERTIES};
 VkPhysicalDeviceProperties2 props={.sType=VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_PROPERTIES_2,.pNext=&ids};vkGetPhysicalDeviceProperties2(pd,&props);
 printf("Vulkan device=%s\n",props.properties.deviceName);if(props.properties.vendorID!=0x10de)return 4;
 GLint uuid_count=0;glGetIntegerv(GL_NUM_DEVICE_UUIDS_EXT,&uuid_count);G();int same=0;
 for(int i=0;i<uuid_count;i++){GLubyte uuid[16];glGetUnsignedBytei_vEXT(GL_DEVICE_UUID_EXT,(GLuint)i,uuid);G();if(!memcmp(uuid,ids.deviceUUID,16))same=1;}
 printf("Vulkan/GL device UUID match=%d\n",same);if(!same)return 4;
 uint32_t nq=0;vkGetPhysicalDeviceQueueFamilyProperties(pd,&nq,NULL);if(nq>64)return 4;
 VkQueueFamilyProperties qp[64];vkGetPhysicalDeviceQueueFamilyProperties(pd,&nq,qp);uint32_t q=UINT32_MAX;
 for(uint32_t i=0;i<nq;i++){if(qp[i].queueFlags&VK_QUEUE_GRAPHICS_BIT){q=i;break;}}
 if(q==UINT32_MAX)return 4;
 float priority=1;VkDeviceQueueCreateInfo qc={.sType=VK_STRUCTURE_TYPE_DEVICE_QUEUE_CREATE_INFO,.queueFamilyIndex=q,.queueCount=1,.pQueuePriorities=&priority};
 const char *exts[]={VK_KHR_EXTERNAL_MEMORY_FD_EXTENSION_NAME,VK_KHR_EXTERNAL_SEMAPHORE_FD_EXTENSION_NAME};
 VkDeviceCreateInfo dc={.sType=VK_STRUCTURE_TYPE_DEVICE_CREATE_INFO,.queueCreateInfoCount=1,.pQueueCreateInfos=&qc,.enabledExtensionCount=2,.ppEnabledExtensionNames=exts};VkDevice dev;V(vkCreateDevice(pd,&dc,NULL,&dev));VkQueue queue;vkGetDeviceQueue(dev,q,0,&queue);
 VkExternalMemoryImageCreateInfo ei={.sType=VK_STRUCTURE_TYPE_EXTERNAL_MEMORY_IMAGE_CREATE_INFO,.handleTypes=VK_EXTERNAL_MEMORY_HANDLE_TYPE_OPAQUE_FD_BIT};
 VkImageCreateInfo ii={.sType=VK_STRUCTURE_TYPE_IMAGE_CREATE_INFO,.pNext=&ei,.imageType=VK_IMAGE_TYPE_2D,.format=VK_FORMAT_R8G8B8A8_UNORM,.extent={W,W,1},.mipLevels=1,.arrayLayers=1,.samples=VK_SAMPLE_COUNT_1_BIT,.tiling=VK_IMAGE_TILING_OPTIMAL,.usage=VK_IMAGE_USAGE_TRANSFER_DST_BIT|VK_IMAGE_USAGE_COLOR_ATTACHMENT_BIT|VK_IMAGE_USAGE_SAMPLED_BIT,.sharingMode=VK_SHARING_MODE_EXCLUSIVE,.initialLayout=VK_IMAGE_LAYOUT_UNDEFINED};
 VkImage image;V(vkCreateImage(dev,&ii,NULL,&image));VkMemoryRequirements req;vkGetImageMemoryRequirements(dev,image,&req);
 VkPhysicalDeviceMemoryProperties mp;vkGetPhysicalDeviceMemoryProperties(pd,&mp);uint32_t mt=UINT32_MAX;
 for(uint32_t i=0;i<mp.memoryTypeCount;i++){if((req.memoryTypeBits&(1u<<i))&&(mp.memoryTypes[i].propertyFlags&VK_MEMORY_PROPERTY_DEVICE_LOCAL_BIT)){mt=i;break;}}
 if(mt==UINT32_MAX)return 4;
 printf("device-local allocation bytes=%llu memory flags=0x%x\n",(unsigned long long)req.size,mp.memoryTypes[mt].propertyFlags);
 VkMemoryDedicatedAllocateInfo dedicated={.sType=VK_STRUCTURE_TYPE_MEMORY_DEDICATED_ALLOCATE_INFO,.image=image};
 VkExportMemoryAllocateInfo ex={.sType=VK_STRUCTURE_TYPE_EXPORT_MEMORY_ALLOCATE_INFO,.pNext=&dedicated,.handleTypes=VK_EXTERNAL_MEMORY_HANDLE_TYPE_OPAQUE_FD_BIT};
 VkMemoryAllocateInfo ai={.sType=VK_STRUCTURE_TYPE_MEMORY_ALLOCATE_INFO,.pNext=&ex,.allocationSize=req.size,.memoryTypeIndex=mt};VkDeviceMemory mem;V(vkAllocateMemory(dev,&ai,NULL,&mem));V(vkBindImageMemory(dev,image,mem,0));
 VkExportSemaphoreCreateInfo es={.sType=VK_STRUCTURE_TYPE_EXPORT_SEMAPHORE_CREATE_INFO,.handleTypes=VK_EXTERNAL_SEMAPHORE_HANDLE_TYPE_OPAQUE_FD_BIT};VkSemaphoreCreateInfo si={.sType=VK_STRUCTURE_TYPE_SEMAPHORE_CREATE_INFO,.pNext=&es};VkSemaphore sem;V(vkCreateSemaphore(dev,&si,NULL,&sem));
 VkCommandPoolCreateInfo pc={.sType=VK_STRUCTURE_TYPE_COMMAND_POOL_CREATE_INFO,.queueFamilyIndex=q};VkCommandPool pool;V(vkCreateCommandPool(dev,&pc,NULL,&pool));
 VkCommandBufferAllocateInfo ca={.sType=VK_STRUCTURE_TYPE_COMMAND_BUFFER_ALLOCATE_INFO,.commandPool=pool,.level=VK_COMMAND_BUFFER_LEVEL_PRIMARY,.commandBufferCount=1};VkCommandBuffer cb;V(vkAllocateCommandBuffers(dev,&ca,&cb));
 VkCommandBufferBeginInfo bi={.sType=VK_STRUCTURE_TYPE_COMMAND_BUFFER_BEGIN_INFO,.flags=VK_COMMAND_BUFFER_USAGE_ONE_TIME_SUBMIT_BIT};V(vkBeginCommandBuffer(cb,&bi));
 VkImageMemoryBarrier bar={.sType=VK_STRUCTURE_TYPE_IMAGE_MEMORY_BARRIER,.oldLayout=VK_IMAGE_LAYOUT_UNDEFINED,.newLayout=VK_IMAGE_LAYOUT_TRANSFER_DST_OPTIMAL,.dstAccessMask=VK_ACCESS_TRANSFER_WRITE_BIT,.srcQueueFamilyIndex=VK_QUEUE_FAMILY_IGNORED,.dstQueueFamilyIndex=VK_QUEUE_FAMILY_IGNORED,.image=image,.subresourceRange={VK_IMAGE_ASPECT_COLOR_BIT,0,1,0,1}};
 vkCmdPipelineBarrier(cb,VK_PIPELINE_STAGE_TOP_OF_PIPE_BIT,VK_PIPELINE_STAGE_TRANSFER_BIT,0,0,NULL,0,NULL,1,&bar);
 VkClearColorValue color={.float32={0.25f,0.5f,0.75f,1.0f}};vkCmdClearColorImage(cb,image,VK_IMAGE_LAYOUT_TRANSFER_DST_OPTIMAL,&color,1,&bar.subresourceRange);
 bar.oldLayout=VK_IMAGE_LAYOUT_TRANSFER_DST_OPTIMAL;bar.newLayout=VK_IMAGE_LAYOUT_GENERAL;bar.srcAccessMask=VK_ACCESS_TRANSFER_WRITE_BIT;bar.dstAccessMask=0;bar.srcQueueFamilyIndex=q;bar.dstQueueFamilyIndex=VK_QUEUE_FAMILY_EXTERNAL;
 vkCmdPipelineBarrier(cb,VK_PIPELINE_STAGE_TRANSFER_BIT,VK_PIPELINE_STAGE_BOTTOM_OF_PIPE_BIT,0,0,NULL,0,NULL,1,&bar);V(vkEndCommandBuffer(cb));
 VkFenceCreateInfo fc={.sType=VK_STRUCTURE_TYPE_FENCE_CREATE_INFO};VkFence fence;V(vkCreateFence(dev,&fc,NULL,&fence));
 VkSubmitInfo submit={.sType=VK_STRUCTURE_TYPE_SUBMIT_INFO,.commandBufferCount=1,.pCommandBuffers=&cb,.signalSemaphoreCount=1,.pSignalSemaphores=&sem};V(vkQueueSubmit(queue,1,&submit,fence));
 /* On failure exit process, never free possibly submitted resources piecemeal. */
 V(vkWaitForFences(dev,1,&fence,VK_TRUE,5000000000ull));puts("Vulkan clear/fence complete; external ownership release recorded");
 PFN_vkGetMemoryFdKHR getmem=(PFN_vkGetMemoryFdKHR)vkGetDeviceProcAddr(dev,"vkGetMemoryFdKHR");PFN_vkGetSemaphoreFdKHR getsem=(PFN_vkGetSemaphoreFdKHR)vkGetDeviceProcAddr(dev,"vkGetSemaphoreFdKHR");if(!getmem||!getsem)return 4;
 VkMemoryGetFdInfoKHR mf={.sType=VK_STRUCTURE_TYPE_MEMORY_GET_FD_INFO_KHR,.memory=mem,.handleType=VK_EXTERNAL_MEMORY_HANDLE_TYPE_OPAQUE_FD_BIT};int mfd;V(getmem(dev,&mf,&mfd));
 VkSemaphoreGetFdInfoKHR sf={.sType=VK_STRUCTURE_TYPE_SEMAPHORE_GET_FD_INFO_KHR,.semaphore=sem,.handleType=VK_EXTERNAL_SEMAPHORE_HANDLE_TYPE_OPAQUE_FD_BIT};int sfd;V(getsem(dev,&sf,&sfd));printf("exported OPAQUE_FD memory=%d semaphore=%d (not DMA-BUF)\n",mfd,sfd);
 GLuint gm,gs,tex;glCreateMemoryObjectsEXT(1,&gm);G();GLint yes=GL_TRUE;glMemoryObjectParameterivEXT(gm,GL_DEDICATED_MEMORY_OBJECT_EXT,&yes);G();glImportMemoryFdEXT(gm,req.size,GL_HANDLE_TYPE_OPAQUE_FD_EXT,mfd);G();
 glGenTextures(1,&tex);glBindTexture(GL_TEXTURE_2D,tex);glTexParameteri(GL_TEXTURE_2D,GL_TEXTURE_TILING_EXT,GL_OPTIMAL_TILING_EXT);G();glTexStorageMem2DEXT(GL_TEXTURE_2D,1,GL_RGBA8,W,W,gm,0);G();
 glTexParameteri(GL_TEXTURE_2D,GL_TEXTURE_MIN_FILTER,GL_NEAREST);glTexParameteri(GL_TEXTURE_2D,GL_TEXTURE_MAG_FILTER,GL_NEAREST);G();
 glGenSemaphoresEXT(1,&gs);glImportSemaphoreFdEXT(gs,GL_HANDLE_TYPE_OPAQUE_FD_EXT,sfd);G();GLenum layout=GL_LAYOUT_GENERAL_EXT;glWaitSemaphoreEXT(gs,0,NULL,1,&tex,&layout);G();glFinish();G();puts("GL imported device-local allocation and waited on Vulkan semaphore");
 GdkGLTextureBuilder *builder=gdk_gl_texture_builder_new();gdk_gl_texture_builder_set_context(builder,ctx);gdk_gl_texture_builder_set_id(builder,tex);gdk_gl_texture_builder_set_width(builder,W);gdk_gl_texture_builder_set_height(builder,W);gdk_gl_texture_builder_set_format(builder,GDK_MEMORY_R8G8B8A8_PREMULTIPLIED);
 unsigned calls=0;GdkTexture *texture=gdk_gl_texture_builder_build(builder,released,&calls);if(!texture)return 5;
 unsigned char pixels[W*W*4];gdk_texture_download(texture,pixels,W*4);printf("GTK diagnostic download BGRA=%u,%u,%u,%u\n",pixels[0],pixels[1],pixels[2],pixels[3]);
 for(unsigned i=0;i<W*W;i++){unsigned char *p=&pixels[i*4];if(p[0]<190||p[0]>192||p[1]<127||p[1]>129||p[2]<63||p[2]>65||p[3]!=255){fprintf(stderr,"pixel mismatch at %u\n",i);return 6;}}
 puts("all 256 GTK pixels match Vulkan clear; no CPU pixel upload used");g_object_unref(texture);g_object_unref(builder);printf("GTK texture release callbacks=%u\n",calls);if(calls!=1)return 7;
 gdk_gl_context_make_current(ctx);glFinish();glDeleteTextures(1,&tex);glDeleteSemaphoresEXT(1,&gs);glDeleteMemoryObjectsEXT(1,&gm);G();
 vkDestroyFence(dev,fence,NULL);vkDestroyCommandPool(dev,pool,NULL);vkDestroySemaphore(dev,sem,NULL);vkDestroyImage(dev,image,NULL);vkFreeMemory(dev,mem,NULL);vkDestroyDevice(dev,NULL);vkDestroyInstance(instance,NULL);gdk_gl_context_clear_current();g_object_unref(ctx);return 0;
}
