#include <gtk/gtk.h>
#include <epoxy/gl.h>
#include <vulkan/vulkan.h>
#include <stdio.h>
#include <string.h>
int main(void) {
 if (!gtk_init_check()) return 2;
 GdkDisplay *d=gdk_display_get_default(); GError *e=NULL;
 GdkGLContext *c=gdk_display_create_gl_context(d,&e);
 if (!c || !gdk_gl_context_realize(c,&e)) {fprintf(stderr,"GL context: %s\n",e?e->message:"none"); return 3;}
 gdk_gl_context_make_current(c);
 printf("GDK=%s GL_VENDOR=%s GL_RENDERER=%s GL_VERSION=%s\n",G_OBJECT_TYPE_NAME(d),glGetString(GL_VENDOR),glGetString(GL_RENDERER),glGetString(GL_VERSION));
 const char *exts[]={"GL_EXT_memory_object","GL_EXT_memory_object_fd","GL_EXT_semaphore","GL_EXT_semaphore_fd"};
 for(unsigned i=0;i<4;i++) printf("%s=%d\n",exts[i],epoxy_has_gl_extension(exts[i]));
 VkApplicationInfo ai={.sType=VK_STRUCTURE_TYPE_APPLICATION_INFO,.pApplicationName="at02-cap",.apiVersion=VK_API_VERSION_1_1};
 VkInstanceCreateInfo ci={.sType=VK_STRUCTURE_TYPE_INSTANCE_CREATE_INFO,.pApplicationInfo=&ai}; VkInstance in;
 if(vkCreateInstance(&ci,NULL,&in)!=VK_SUCCESS) return 4;
 uint32_t n=0; vkEnumeratePhysicalDevices(in,&n,NULL); VkPhysicalDevice devs[16]; if(n>16)return 5; vkEnumeratePhysicalDevices(in,&n,devs);
 for(uint32_t i=0;i<n;i++) {
  VkPhysicalDeviceProperties p; vkGetPhysicalDeviceProperties(devs[i],&p); printf("Vulkan device=%s\n",p.deviceName);
  VkPhysicalDeviceExternalImageFormatInfo ex={.sType=VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_EXTERNAL_IMAGE_FORMAT_INFO,.handleType=VK_EXTERNAL_MEMORY_HANDLE_TYPE_OPAQUE_FD_BIT};
  VkPhysicalDeviceImageFormatInfo2 fi={.sType=VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_IMAGE_FORMAT_INFO_2,.pNext=&ex,.format=VK_FORMAT_R8G8B8A8_UNORM,.type=VK_IMAGE_TYPE_2D,.tiling=VK_IMAGE_TILING_OPTIMAL,.usage=VK_IMAGE_USAGE_COLOR_ATTACHMENT_BIT|VK_IMAGE_USAGE_SAMPLED_BIT|VK_IMAGE_USAGE_TRANSFER_DST_BIT};
  VkExternalImageFormatProperties out={.sType=VK_STRUCTURE_TYPE_EXTERNAL_IMAGE_FORMAT_PROPERTIES}; VkImageFormatProperties2 fp={.sType=VK_STRUCTURE_TYPE_IMAGE_FORMAT_PROPERTIES_2,.pNext=&out};
  VkResult r=vkGetPhysicalDeviceImageFormatProperties2(devs[i],&fi,&fp);
  printf("RGBA8 optimal OPAQUE_FD query=%d externalFeatures=0x%x compatible=0x%x\n",r,out.externalMemoryProperties.externalMemoryFeatures,out.externalMemoryProperties.compatibleHandleTypes);
  VkPhysicalDeviceExternalSemaphoreInfo si={.sType=VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_EXTERNAL_SEMAPHORE_INFO,.handleType=VK_EXTERNAL_SEMAPHORE_HANDLE_TYPE_OPAQUE_FD_BIT};
  VkExternalSemaphoreProperties sp={.sType=VK_STRUCTURE_TYPE_EXTERNAL_SEMAPHORE_PROPERTIES}; vkGetPhysicalDeviceExternalSemaphoreProperties(devs[i],&si,&sp);
  printf("OPAQUE_FD semaphore features=0x%x compatible=0x%x\n",sp.externalSemaphoreFeatures,sp.compatibleHandleTypes);
 }
 vkDestroyInstance(in,NULL); gdk_gl_context_clear_current();g_object_unref(c); return 0;
}
