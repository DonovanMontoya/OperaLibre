// What this program asks of a graphics card, through Vulkan, which comes with the drivers of AMD, Intel and NVIDIA on Windows
// and Linux. The driver is looked for when the program runs, so one build serves machines with and without a card.
//
// Every function answers a negative number when something failed. After that the card is not to be used any more, and
// `opl_card_why` says what it was. One card, one thread.
#include <stddef.h>
#include <stdint.h>
#include <string.h>

extern const uint32_t *const opl_card_programs[];
extern const uint32_t opl_card_program_sizes[];
extern const uint32_t opl_card_program_count;

#if defined(_WIN32) || defined(__linux__)
#include <stdlib.h>
#ifdef _WIN32
#define WIN32_LEAN_AND_MEAN
#include <windows.h>
#else
#include <dlfcn.h>
#endif

#ifdef OPL_CARD_CHECK
// `tools/verify_card.py` compiles this file once more with Khronos' own header, to see that what follows agrees with it.
#define VK_NO_PROTOTYPES
#include <vulkan/vulkan_core.h>
#else
// The part of Vulkan 1.0 that is used here, under its own names.
typedef struct VkInstance_T *VkInstance; typedef struct VkPhysicalDevice_T *VkPhysicalDevice; typedef struct VkDevice_T *VkDevice; typedef struct VkQueue_T *VkQueue; typedef struct VkCommandBuffer_T *VkCommandBuffer;
typedef struct VkBuffer_T *VkBuffer; typedef struct VkDeviceMemory_T *VkDeviceMemory; typedef struct VkShaderModule_T *VkShaderModule; typedef struct VkDescriptorSetLayout_T *VkDescriptorSetLayout; typedef struct VkPipelineLayout_T *VkPipelineLayout;
typedef struct VkPipeline_T *VkPipeline; typedef struct VkDescriptorPool_T *VkDescriptorPool; typedef struct VkDescriptorSet_T *VkDescriptorSet; typedef struct VkCommandPool_T *VkCommandPool; typedef struct VkFence_T *VkFence;
typedef int32_t VkResult; typedef uint32_t VkFlags; typedef uint32_t VkBool32; typedef uint64_t VkDeviceSize;
enum { VK_SUCCESS = 0, VK_TIMEOUT = 2, VK_ERROR_DEVICE_LOST = -4, VK_QUEUE_COMPUTE_BIT = 2, VK_MEMORY_PROPERTY_DEVICE_LOCAL_BIT = 1, VK_MEMORY_PROPERTY_HOST_VISIBLE_BIT = 2, VK_MEMORY_PROPERTY_HOST_COHERENT_BIT = 4, VK_MEMORY_PROPERTY_HOST_CACHED_BIT = 8,
    VK_BUFFER_USAGE_TRANSFER_SRC_BIT = 1, VK_BUFFER_USAGE_TRANSFER_DST_BIT = 2, VK_BUFFER_USAGE_STORAGE_BUFFER_BIT = 32, VK_DESCRIPTOR_TYPE_STORAGE_BUFFER = 7, VK_SHADER_STAGE_COMPUTE_BIT = 32, VK_PIPELINE_BIND_POINT_COMPUTE = 1,
    VK_PIPELINE_STAGE_COMPUTE_SHADER_BIT = 0x800, VK_PIPELINE_STAGE_TRANSFER_BIT = 0x1000, VK_PIPELINE_STAGE_HOST_BIT = 0x4000,
    VK_ACCESS_SHADER_READ_BIT = 0x20, VK_ACCESS_SHADER_WRITE_BIT = 0x40, VK_ACCESS_TRANSFER_READ_BIT = 0x800, VK_ACCESS_TRANSFER_WRITE_BIT = 0x1000, VK_ACCESS_HOST_READ_BIT = 0x2000,
    VK_PHYSICAL_DEVICE_TYPE_INTEGRATED_GPU = 1, VK_PHYSICAL_DEVICE_TYPE_DISCRETE_GPU = 2, VK_PHYSICAL_DEVICE_TYPE_VIRTUAL_GPU = 3, VK_PHYSICAL_DEVICE_TYPE_CPU = 4,
    VK_STRUCTURE_TYPE_APPLICATION_INFO = 0, VK_STRUCTURE_TYPE_INSTANCE_CREATE_INFO = 1, VK_STRUCTURE_TYPE_DEVICE_QUEUE_CREATE_INFO = 2, VK_STRUCTURE_TYPE_DEVICE_CREATE_INFO = 3, VK_STRUCTURE_TYPE_SUBMIT_INFO = 4,
    VK_STRUCTURE_TYPE_MEMORY_ALLOCATE_INFO = 5, VK_STRUCTURE_TYPE_FENCE_CREATE_INFO = 8, VK_STRUCTURE_TYPE_BUFFER_CREATE_INFO = 12, VK_STRUCTURE_TYPE_SHADER_MODULE_CREATE_INFO = 16, VK_STRUCTURE_TYPE_PIPELINE_SHADER_STAGE_CREATE_INFO = 18,
    VK_STRUCTURE_TYPE_COMPUTE_PIPELINE_CREATE_INFO = 29, VK_STRUCTURE_TYPE_PIPELINE_LAYOUT_CREATE_INFO = 30, VK_STRUCTURE_TYPE_DESCRIPTOR_SET_LAYOUT_CREATE_INFO = 32, VK_STRUCTURE_TYPE_DESCRIPTOR_POOL_CREATE_INFO = 33,
    VK_STRUCTURE_TYPE_DESCRIPTOR_SET_ALLOCATE_INFO = 34, VK_STRUCTURE_TYPE_WRITE_DESCRIPTOR_SET = 35, VK_STRUCTURE_TYPE_COMMAND_POOL_CREATE_INFO = 39, VK_STRUCTURE_TYPE_COMMAND_BUFFER_ALLOCATE_INFO = 40,
    VK_STRUCTURE_TYPE_COMMAND_BUFFER_BEGIN_INFO = 42, VK_STRUCTURE_TYPE_MEMORY_BARRIER = 46, VK_COMMAND_POOL_CREATE_RESET_COMMAND_BUFFER_BIT = 2, VK_COMMAND_BUFFER_USAGE_ONE_TIME_SUBMIT_BIT = 1 };
typedef struct { int32_t sType; const void *pNext; const char *pApplicationName; uint32_t applicationVersion; const char *pEngineName; uint32_t engineVersion, apiVersion; } VkApplicationInfo;
typedef struct { int32_t sType; const void *pNext; VkFlags flags; const VkApplicationInfo *pApplicationInfo; uint32_t enabledLayerCount; const char *const *ppEnabledLayerNames; uint32_t enabledExtensionCount; const char *const *ppEnabledExtensionNames; } VkInstanceCreateInfo;
typedef struct { uint32_t before[7], maxStorageBufferRange, maxPushConstantsSize, after[117]; } VkPhysicalDeviceLimits;
typedef struct { uint32_t apiVersion, driverVersion, vendorID, deviceID; int32_t deviceType; char deviceName[256]; uint8_t pipelineCacheUUID[16]; uint64_t align[0]; VkPhysicalDeviceLimits limits; uint32_t sparseProperties[5]; } VkPhysicalDeviceProperties;
typedef struct { VkFlags propertyFlags; uint32_t heapIndex; } VkMemoryType;
typedef struct { VkDeviceSize size; VkFlags flags; } VkMemoryHeap;
typedef struct { uint32_t memoryTypeCount; VkMemoryType memoryTypes[32]; uint32_t memoryHeapCount; VkMemoryHeap memoryHeaps[16]; } VkPhysicalDeviceMemoryProperties;
typedef struct { VkFlags queueFlags; uint32_t queueCount, timestampValidBits, minImageTransferGranularity[3]; } VkQueueFamilyProperties;
typedef struct { int32_t sType; const void *pNext; VkFlags flags; uint32_t queueFamilyIndex, queueCount; const float *pQueuePriorities; } VkDeviceQueueCreateInfo;
typedef struct { int32_t sType; const void *pNext; VkFlags flags; uint32_t queueCreateInfoCount; const VkDeviceQueueCreateInfo *pQueueCreateInfos; uint32_t enabledLayerCount; const char *const *ppEnabledLayerNames; uint32_t enabledExtensionCount; const char *const *ppEnabledExtensionNames; const void *pEnabledFeatures; } VkDeviceCreateInfo;
typedef struct { int32_t sType; const void *pNext; VkFlags flags; VkDeviceSize size; VkFlags usage; int32_t sharingMode; uint32_t queueFamilyIndexCount; const uint32_t *pQueueFamilyIndices; } VkBufferCreateInfo;
typedef struct { VkDeviceSize size, alignment; uint32_t memoryTypeBits; } VkMemoryRequirements;
typedef struct { int32_t sType; const void *pNext; VkDeviceSize allocationSize; uint32_t memoryTypeIndex; } VkMemoryAllocateInfo;
typedef struct { int32_t sType; const void *pNext; VkFlags flags; size_t codeSize; const uint32_t *pCode; } VkShaderModuleCreateInfo;
typedef struct { uint32_t binding; int32_t descriptorType; uint32_t descriptorCount; VkFlags stageFlags; const void *pImmutableSamplers; } VkDescriptorSetLayoutBinding;
typedef struct { int32_t sType; const void *pNext; VkFlags flags; uint32_t bindingCount; const VkDescriptorSetLayoutBinding *pBindings; } VkDescriptorSetLayoutCreateInfo;
typedef struct { VkFlags stageFlags; uint32_t offset, size; } VkPushConstantRange;
typedef struct { int32_t sType; const void *pNext; VkFlags flags; uint32_t setLayoutCount; const VkDescriptorSetLayout *pSetLayouts; uint32_t pushConstantRangeCount; const VkPushConstantRange *pPushConstantRanges; } VkPipelineLayoutCreateInfo;
typedef struct { int32_t sType; const void *pNext; VkFlags flags; int32_t stage; VkShaderModule module; const char *pName; const void *pSpecializationInfo; } VkPipelineShaderStageCreateInfo;
typedef struct { int32_t sType; const void *pNext; VkFlags flags; VkPipelineShaderStageCreateInfo stage; VkPipelineLayout layout; VkPipeline basePipelineHandle; int32_t basePipelineIndex; } VkComputePipelineCreateInfo;
typedef struct { int32_t type; uint32_t descriptorCount; } VkDescriptorPoolSize;
typedef struct { int32_t sType; const void *pNext; VkFlags flags; uint32_t maxSets, poolSizeCount; const VkDescriptorPoolSize *pPoolSizes; } VkDescriptorPoolCreateInfo;
typedef struct { int32_t sType; const void *pNext; VkDescriptorPool descriptorPool; uint32_t descriptorSetCount; const VkDescriptorSetLayout *pSetLayouts; } VkDescriptorSetAllocateInfo;
typedef struct { VkBuffer buffer; VkDeviceSize offset, range; } VkDescriptorBufferInfo;
typedef struct { int32_t sType; const void *pNext; VkDescriptorSet dstSet; uint32_t dstBinding, dstArrayElement, descriptorCount; int32_t descriptorType; const void *pImageInfo; const VkDescriptorBufferInfo *pBufferInfo; const void *pTexelBufferView; } VkWriteDescriptorSet;
typedef struct { int32_t sType; const void *pNext; VkFlags flags; uint32_t queueFamilyIndex; } VkCommandPoolCreateInfo;
typedef struct { int32_t sType; const void *pNext; VkCommandPool commandPool; int32_t level; uint32_t commandBufferCount; } VkCommandBufferAllocateInfo;
typedef struct { int32_t sType; const void *pNext; VkFlags flags; const void *pInheritanceInfo; } VkCommandBufferBeginInfo;
typedef struct { int32_t sType; const void *pNext; VkFlags srcAccessMask, dstAccessMask; } VkMemoryBarrier;
typedef struct { VkDeviceSize srcOffset, dstOffset, size; } VkBufferCopy;
typedef struct { int32_t sType; const void *pNext; uint32_t waitSemaphoreCount; const void *pWaitSemaphores; const VkFlags *pWaitDstStageMask; uint32_t commandBufferCount; const VkCommandBuffer *pCommandBuffers; uint32_t signalSemaphoreCount; const void *pSignalSemaphores; } VkSubmitInfo;
typedef struct { int32_t sType; const void *pNext; VkFlags flags; } VkFenceCreateInfo;
#endif

// Every function of Vulkan's that is called, with its answer and what it takes.
#define GLOBAL(X) X(VkResult, vkCreateInstance, (const VkInstanceCreateInfo *, const void *, VkInstance *))
#define CALLS(X) \
    X(void, vkDestroyInstance, (VkInstance, const void *)) \
    X(VkResult, vkEnumeratePhysicalDevices, (VkInstance, uint32_t *, VkPhysicalDevice *)) \
    X(void, vkGetPhysicalDeviceProperties, (VkPhysicalDevice, VkPhysicalDeviceProperties *)) \
    X(void, vkGetPhysicalDeviceMemoryProperties, (VkPhysicalDevice, VkPhysicalDeviceMemoryProperties *)) \
    X(void, vkGetPhysicalDeviceQueueFamilyProperties, (VkPhysicalDevice, uint32_t *, VkQueueFamilyProperties *)) \
    X(VkResult, vkCreateDevice, (VkPhysicalDevice, const VkDeviceCreateInfo *, const void *, VkDevice *)) \
    X(void, vkDestroyDevice, (VkDevice, const void *)) \
    X(VkResult, vkDeviceWaitIdle, (VkDevice)) \
    X(void, vkGetDeviceQueue, (VkDevice, uint32_t, uint32_t, VkQueue *)) \
    X(VkResult, vkCreateBuffer, (VkDevice, const VkBufferCreateInfo *, const void *, VkBuffer *)) \
    X(void, vkDestroyBuffer, (VkDevice, VkBuffer, const void *)) \
    X(void, vkGetBufferMemoryRequirements, (VkDevice, VkBuffer, VkMemoryRequirements *)) \
    X(VkResult, vkAllocateMemory, (VkDevice, const VkMemoryAllocateInfo *, const void *, VkDeviceMemory *)) \
    X(void, vkFreeMemory, (VkDevice, VkDeviceMemory, const void *)) \
    X(VkResult, vkBindBufferMemory, (VkDevice, VkBuffer, VkDeviceMemory, VkDeviceSize)) \
    X(VkResult, vkMapMemory, (VkDevice, VkDeviceMemory, VkDeviceSize, VkDeviceSize, VkFlags, void **)) \
    X(VkResult, vkCreateShaderModule, (VkDevice, const VkShaderModuleCreateInfo *, const void *, VkShaderModule *)) \
    X(void, vkDestroyShaderModule, (VkDevice, VkShaderModule, const void *)) \
    X(VkResult, vkCreateDescriptorSetLayout, (VkDevice, const VkDescriptorSetLayoutCreateInfo *, const void *, VkDescriptorSetLayout *)) \
    X(void, vkDestroyDescriptorSetLayout, (VkDevice, VkDescriptorSetLayout, const void *)) \
    X(VkResult, vkCreatePipelineLayout, (VkDevice, const VkPipelineLayoutCreateInfo *, const void *, VkPipelineLayout *)) \
    X(void, vkDestroyPipelineLayout, (VkDevice, VkPipelineLayout, const void *)) \
    X(VkResult, vkCreateComputePipelines, (VkDevice, const void *, uint32_t, const VkComputePipelineCreateInfo *, const void *, VkPipeline *)) \
    X(void, vkDestroyPipeline, (VkDevice, VkPipeline, const void *)) \
    X(VkResult, vkCreateDescriptorPool, (VkDevice, const VkDescriptorPoolCreateInfo *, const void *, VkDescriptorPool *)) \
    X(void, vkDestroyDescriptorPool, (VkDevice, VkDescriptorPool, const void *)) \
    X(VkResult, vkResetDescriptorPool, (VkDevice, VkDescriptorPool, VkFlags)) \
    X(VkResult, vkAllocateDescriptorSets, (VkDevice, const VkDescriptorSetAllocateInfo *, VkDescriptorSet *)) \
    X(void, vkUpdateDescriptorSets, (VkDevice, uint32_t, const VkWriteDescriptorSet *, uint32_t, const void *)) \
    X(VkResult, vkCreateCommandPool, (VkDevice, const VkCommandPoolCreateInfo *, const void *, VkCommandPool *)) \
    X(void, vkDestroyCommandPool, (VkDevice, VkCommandPool, const void *)) \
    X(VkResult, vkAllocateCommandBuffers, (VkDevice, const VkCommandBufferAllocateInfo *, VkCommandBuffer *)) \
    X(VkResult, vkBeginCommandBuffer, (VkCommandBuffer, const VkCommandBufferBeginInfo *)) \
    X(VkResult, vkEndCommandBuffer, (VkCommandBuffer)) \
    X(void, vkCmdBindPipeline, (VkCommandBuffer, int32_t, VkPipeline)) \
    X(void, vkCmdBindDescriptorSets, (VkCommandBuffer, int32_t, VkPipelineLayout, uint32_t, uint32_t, const VkDescriptorSet *, uint32_t, const uint32_t *)) \
    X(void, vkCmdPushConstants, (VkCommandBuffer, VkPipelineLayout, VkFlags, uint32_t, uint32_t, const void *)) \
    X(void, vkCmdDispatch, (VkCommandBuffer, uint32_t, uint32_t, uint32_t)) \
    X(void, vkCmdCopyBuffer, (VkCommandBuffer, VkBuffer, VkBuffer, uint32_t, const VkBufferCopy *)) \
    X(void, vkCmdPipelineBarrier, (VkCommandBuffer, VkFlags, VkFlags, VkFlags, uint32_t, const VkMemoryBarrier *, uint32_t, const void *, uint32_t, const void *)) \
    X(VkResult, vkQueueSubmit, (VkQueue, uint32_t, const VkSubmitInfo *, VkFence)) \
    X(VkResult, vkCreateFence, (VkDevice, const VkFenceCreateInfo *, const void *, VkFence *)) \
    X(void, vkDestroyFence, (VkDevice, VkFence, const void *)) \
    X(VkResult, vkResetFences, (VkDevice, uint32_t, const VkFence *)) \
    X(VkResult, vkWaitForFences, (VkDevice, uint32_t, const VkFence *, VkBool32, uint64_t))
#define DECLARE(answer, name, takes) static answer (*my_##name) takes;
GLOBAL(DECLARE) CALLS(DECLARE)
static void *(*find)(VkInstance, const char *);

enum { SLOTS = 5, MOST_WORDS = 32, MOST_ROOMS = 256, MOST_PARTS = 4096, MOST_SETS = 2048, MOST_PROGRAMS = 32 };
#define CHUNK ((uint64_t)64 << 20)
#define DESK ((uint64_t)16 << 20)
#define ALIGNED(n) (((n) + 255) & ~(uint64_t)255)

typedef struct { VkBuffer buffer; VkDeviceMemory memory; uint64_t size, used; uint8_t *mapped; } Room;
typedef struct { int32_t room; uint64_t at, size; } Part;
typedef struct { int32_t parts[SLOTS]; VkDescriptorSet set; } Set;

static struct {
    VkInstance instance; VkPhysicalDevice physical; VkDevice device; VkQueue queue; uint32_t family;
    VkPhysicalDeviceMemoryProperties memory; uint64_t widest;
    VkDescriptorSetLayout slots; VkPipelineLayout layout; VkPipeline programs[MOST_PROGRAMS]; VkDescriptorPool pool;
    VkCommandPool commands; VkCommandBuffer list; VkFence fence;
    Room rooms[MOST_ROOMS]; int32_t room_count;
    Part parts[MOST_PARTS]; int32_t part_count;
    Set sets[MOST_SETS]; int32_t set_count, table[MOST_SETS * 2];
    int32_t desk; uint64_t desk_used;
    int writing, dirty, broken, lost;
} card;
static const char *failed_at = "";
static int32_t failed_with;

static int32_t failed(const char *where, int32_t with) {
    if (!card.broken) { failed_at = where; failed_with = with; }
    card.broken = 1;
    if (with == VK_TIMEOUT || with == VK_ERROR_DEVICE_LOST) card.lost = 1;
    return -1;
}
#define TRY(call) do { VkResult r_ = my_##call; if (r_ != VK_SUCCESS) return failed(#call, r_); } while (0)

static int load(void) {
    if (find) return 1;
    // Overlays of shops and recorders hang themselves into every program that uses Vulkan. This one has nothing to show.
#ifdef _WIN32
    SetEnvironmentVariableA("VK_LOADER_LAYERS_DISABLE", "~implicit~");
    HMODULE library = LoadLibraryExA("vulkan-1.dll", NULL, LOAD_LIBRARY_SEARCH_SYSTEM32);
    if (library) find = (void *(*)(VkInstance, const char *))(void *)GetProcAddress(library, "vkGetInstanceProcAddr");
#else
    setenv("VK_LOADER_LAYERS_DISABLE", "~implicit~", 0);
    // NVIDIA's library turns to the desktop where there is one, and waits for ever when that does not answer.
    unsetenv("DISPLAY"); unsetenv("WAYLAND_DISPLAY");
    void *library = dlopen("libvulkan.so.1", RTLD_NOW | RTLD_LOCAL);
    if (library) find = (void *(*)(VkInstance, const char *))dlsym(library, "vkGetInstanceProcAddr");
#endif
    return find != NULL;
}

// A real card before one inside the processor, and either before what only pretends to be one.
static int worth(int32_t type, int software) {
    switch (type) {
        case VK_PHYSICAL_DEVICE_TYPE_DISCRETE_GPU: return software ? 0 : 5;
        case VK_PHYSICAL_DEVICE_TYPE_VIRTUAL_GPU: return software ? 0 : 4;
        case VK_PHYSICAL_DEVICE_TYPE_INTEGRATED_GPU: return software ? 0 : 3;
        case VK_PHYSICAL_DEVICE_TYPE_CPU: return software ? 5 : 0;
        default: return software ? 0 : 1;
    }
}

static int32_t memory_kind(uint32_t bits, VkFlags wanted) {
    for (uint32_t i = 0; i < card.memory.memoryTypeCount; i++) if ((bits >> i & 1) && (card.memory.memoryTypes[i].propertyFlags & wanted) == wanted) return (int32_t)i;
    return -1;
}

// A buffer with memory of its own. `here`: where this program can write and read it.
static int32_t make_room(uint64_t size, int here) {
    if (card.room_count == MOST_ROOMS) return failed("rooms", 0);
    Room *r = &card.rooms[card.room_count];
    memset(r, 0, sizeof *r);
    VkBufferCreateInfo b = { .sType = VK_STRUCTURE_TYPE_BUFFER_CREATE_INFO, .size = size, .usage = VK_BUFFER_USAGE_STORAGE_BUFFER_BIT | VK_BUFFER_USAGE_TRANSFER_SRC_BIT | VK_BUFFER_USAGE_TRANSFER_DST_BIT };
    TRY(vkCreateBuffer(card.device, &b, NULL, &r->buffer));
    card.room_count++;
    VkMemoryRequirements need;
    my_vkGetBufferMemoryRequirements(card.device, r->buffer, &need);
    const VkFlags seen = VK_MEMORY_PROPERTY_HOST_VISIBLE_BIT | VK_MEMORY_PROPERTY_HOST_COHERENT_BIT;
    int32_t kind = here ? memory_kind(need.memoryTypeBits, seen | VK_MEMORY_PROPERTY_HOST_CACHED_BIT) : memory_kind(need.memoryTypeBits, VK_MEMORY_PROPERTY_DEVICE_LOCAL_BIT);
    if (kind < 0) kind = memory_kind(need.memoryTypeBits, here ? seen : 0);
    if (kind < 0) return failed("memory", 0);
    VkMemoryAllocateInfo a = { .sType = VK_STRUCTURE_TYPE_MEMORY_ALLOCATE_INFO, .allocationSize = need.size, .memoryTypeIndex = (uint32_t)kind };
    TRY(vkAllocateMemory(card.device, &a, NULL, &r->memory));
    TRY(vkBindBufferMemory(card.device, r->buffer, r->memory, 0));
    if (here) { void *at = NULL; TRY(vkMapMemory(card.device, r->memory, 0, size, 0, &at)); r->mapped = at; }
    r->size = size;
    return card.room_count - 1;
}

static int32_t begin(void) {
    if (card.broken) return -1;
    if (card.writing) return 0;
    VkCommandBufferBeginInfo b = { .sType = VK_STRUCTURE_TYPE_COMMAND_BUFFER_BEGIN_INFO, .flags = VK_COMMAND_BUFFER_USAGE_ONE_TIME_SUBMIT_BIT };
    TRY(vkBeginCommandBuffer(card.list, &b));
    card.writing = 1; card.dirty = 0;
    return 0;
}

// What was asked for before is done before what follows begins.
static void settle(void) {
    if (!card.dirty) return;
    VkMemoryBarrier m = { .sType = VK_STRUCTURE_TYPE_MEMORY_BARRIER, .srcAccessMask = VK_ACCESS_SHADER_WRITE_BIT | VK_ACCESS_TRANSFER_WRITE_BIT, .dstAccessMask = VK_ACCESS_SHADER_READ_BIT | VK_ACCESS_SHADER_WRITE_BIT | VK_ACCESS_TRANSFER_READ_BIT | VK_ACCESS_TRANSFER_WRITE_BIT };
    const VkFlags both = VK_PIPELINE_STAGE_COMPUTE_SHADER_BIT | VK_PIPELINE_STAGE_TRANSFER_BIT;
    my_vkCmdPipelineBarrier(card.list, both, both, 0, 1, &m, 0, NULL, 0, NULL);
    card.dirty = 0;
}

int32_t opl_card_why(uint8_t *out, size_t room) {
    size_t n = 0;
    for (const char *c = failed_at; *c && *c != '(' && n < room; c++) out[n++] = (uint8_t)*c;
    if (!failed_with) return (int32_t)n;
    char number[14]; int k = 0; int64_t v = failed_with < 0 ? -(int64_t)failed_with : failed_with;
    do { number[k++] = (char)('0' + v % 10); v /= 10; } while (v);
    if (failed_with < 0) number[k++] = '-';
    number[k++] = ' ';
    while (k > 0 && n < room) out[n++] = (uint8_t)number[--k];
    return (int32_t)n;
}

int32_t opl_card_close(void) {
    // A card that stopped answering is left as it is: every call could wait for ever. The system clears up behind this program.
    if (card.device && !card.lost) {
        my_vkDeviceWaitIdle(card.device);
        for (int i = 0; i < MOST_PROGRAMS; i++) if (card.programs[i]) my_vkDestroyPipeline(card.device, card.programs[i], NULL);
        for (int32_t i = 0; i < card.room_count; i++) { if (card.rooms[i].buffer) my_vkDestroyBuffer(card.device, card.rooms[i].buffer, NULL); if (card.rooms[i].memory) my_vkFreeMemory(card.device, card.rooms[i].memory, NULL); }
        if (card.fence) my_vkDestroyFence(card.device, card.fence, NULL);
        if (card.commands) my_vkDestroyCommandPool(card.device, card.commands, NULL);
        if (card.pool) my_vkDestroyDescriptorPool(card.device, card.pool, NULL);
        if (card.layout) my_vkDestroyPipelineLayout(card.device, card.layout, NULL);
        if (card.slots) my_vkDestroyDescriptorSetLayout(card.device, card.slots, NULL);
        my_vkDestroyDevice(card.device, NULL);
        my_vkDestroyInstance(card.instance, NULL);
    } else if (card.instance && !card.device) my_vkDestroyInstance(card.instance, NULL);
    memset(&card, 0, sizeof card);
    return 0;
}

// Finds the best card and gets it ready. Its name, maker and driver go to `name`; the answer is how long that is. `software`: takes
// only what the processor pretends to be, for tests.
int32_t opl_card_open(int32_t software, uint8_t *name, size_t room) {
    opl_card_close();
    if (!load()) return failed("no Vulkan", 0);
#define FIND_GLOBAL(answer, call, takes) my_##call = (answer (*) takes)find(NULL, #call); if (!my_##call) return failed(#call, 0);
    GLOBAL(FIND_GLOBAL)
    VkApplicationInfo app = { .sType = VK_STRUCTURE_TYPE_APPLICATION_INFO, .pApplicationName = "recognizer", .apiVersion = 1u << 22 };
    VkInstanceCreateInfo make = { .sType = VK_STRUCTURE_TYPE_INSTANCE_CREATE_INFO, .pApplicationInfo = &app };
    TRY(vkCreateInstance(&make, NULL, &card.instance));
#define FIND(answer, call, takes) my_##call = (answer (*) takes)find(card.instance, #call); if (!my_##call) return failed(#call, 0);
    CALLS(FIND)
    VkPhysicalDevice all[16];
    uint32_t count = 16;
    VkResult listed = my_vkEnumeratePhysicalDevices(card.instance, &count, all);
    if (listed < 0) return failed("vkEnumeratePhysicalDevices", listed);
    VkPhysicalDeviceProperties p, best;
    int most = 0; uint64_t largest = 0;
    for (uint32_t i = 0; i < count; i++) {
        my_vkGetPhysicalDeviceProperties(all[i], &p);
        VkQueueFamilyProperties queues[16]; uint32_t n = 16, family = 16;
        my_vkGetPhysicalDeviceQueueFamilyProperties(all[i], &n, queues);
        for (uint32_t q = n; q-- > 0;) if (queues[q].queueFlags & VK_QUEUE_COMPUTE_BIT) family = q;
        VkPhysicalDeviceMemoryProperties m; uint64_t own = 0;
        my_vkGetPhysicalDeviceMemoryProperties(all[i], &m);
        for (uint32_t h = 0; h < m.memoryHeapCount; h++) if ((m.memoryHeaps[h].flags & 1) && m.memoryHeaps[h].size > own) own = m.memoryHeaps[h].size;
        int w = worth(p.deviceType, software);
        if (family == 16 || w == 0 || w < most || (w == most && own <= largest)) continue;
        most = w; largest = own; best = p; card.physical = all[i]; card.family = family; card.memory = m; card.widest = p.limits.maxStorageBufferRange;
    }
    if (!most) return failed("no card", 0);
    const float first = 1.0f;
    VkDeviceQueueCreateInfo q = { .sType = VK_STRUCTURE_TYPE_DEVICE_QUEUE_CREATE_INFO, .queueFamilyIndex = card.family, .queueCount = 1, .pQueuePriorities = &first };
    VkDeviceCreateInfo d = { .sType = VK_STRUCTURE_TYPE_DEVICE_CREATE_INFO, .queueCreateInfoCount = 1, .pQueueCreateInfos = &q };
    TRY(vkCreateDevice(card.physical, &d, NULL, &card.device));
    my_vkGetDeviceQueue(card.device, card.family, 0, &card.queue);
    VkDescriptorSetLayoutBinding slots[SLOTS];
    for (uint32_t i = 0; i < SLOTS; i++) slots[i] = (VkDescriptorSetLayoutBinding){ .binding = i, .descriptorType = VK_DESCRIPTOR_TYPE_STORAGE_BUFFER, .descriptorCount = 1, .stageFlags = VK_SHADER_STAGE_COMPUTE_BIT };
    VkDescriptorSetLayoutCreateInfo l = { .sType = VK_STRUCTURE_TYPE_DESCRIPTOR_SET_LAYOUT_CREATE_INFO, .bindingCount = SLOTS, .pBindings = slots };
    TRY(vkCreateDescriptorSetLayout(card.device, &l, NULL, &card.slots));
    VkPushConstantRange words = { .stageFlags = VK_SHADER_STAGE_COMPUTE_BIT, .size = MOST_WORDS * 4 };
    VkPipelineLayoutCreateInfo pl = { .sType = VK_STRUCTURE_TYPE_PIPELINE_LAYOUT_CREATE_INFO, .setLayoutCount = 1, .pSetLayouts = &card.slots, .pushConstantRangeCount = 1, .pPushConstantRanges = &words };
    TRY(vkCreatePipelineLayout(card.device, &pl, NULL, &card.layout));
    VkDescriptorPoolSize size = { .type = VK_DESCRIPTOR_TYPE_STORAGE_BUFFER, .descriptorCount = MOST_SETS * SLOTS };
    VkDescriptorPoolCreateInfo dp = { .sType = VK_STRUCTURE_TYPE_DESCRIPTOR_POOL_CREATE_INFO, .maxSets = MOST_SETS, .poolSizeCount = 1, .pPoolSizes = &size };
    TRY(vkCreateDescriptorPool(card.device, &dp, NULL, &card.pool));
    VkCommandPoolCreateInfo cp = { .sType = VK_STRUCTURE_TYPE_COMMAND_POOL_CREATE_INFO, .flags = VK_COMMAND_POOL_CREATE_RESET_COMMAND_BUFFER_BIT, .queueFamilyIndex = card.family };
    TRY(vkCreateCommandPool(card.device, &cp, NULL, &card.commands));
    VkCommandBufferAllocateInfo cb = { .sType = VK_STRUCTURE_TYPE_COMMAND_BUFFER_ALLOCATE_INFO, .commandPool = card.commands, .commandBufferCount = 1 };
    TRY(vkAllocateCommandBuffers(card.device, &cb, &card.list));
    VkFenceCreateInfo f = { .sType = VK_STRUCTURE_TYPE_FENCE_CREATE_INFO };
    TRY(vkCreateFence(card.device, &f, NULL, &card.fence));
    card.desk = make_room(DESK, 1);
    if (card.desk < 0) return -1;
    size_t n = 0;
    best.deviceName[255] = 0;
    for (const char *c = best.deviceName; *c && n < room; c++) name[n++] = (uint8_t)*c;
    const uint32_t tail[3] = { best.vendorID, best.deviceID, best.driverVersion };
    for (int i = 0; i < 3; i++) for (int k = 32; k >= 0; k -= 4) if (n < room) name[n++] = k == 32 ? '|' : (uint8_t)"0123456789abcdef"[tail[i] >> k & 15];
    return (int32_t)n;
}

// Hands over what was asked for and waits until it is done, but no longer than this.
int32_t opl_card_go(uint32_t milliseconds) {
    if (card.broken) return -1;
    if (!card.writing) return 0;
    VkMemoryBarrier m = { .sType = VK_STRUCTURE_TYPE_MEMORY_BARRIER, .srcAccessMask = VK_ACCESS_SHADER_WRITE_BIT | VK_ACCESS_TRANSFER_WRITE_BIT, .dstAccessMask = VK_ACCESS_HOST_READ_BIT };
    my_vkCmdPipelineBarrier(card.list, VK_PIPELINE_STAGE_COMPUTE_SHADER_BIT | VK_PIPELINE_STAGE_TRANSFER_BIT, VK_PIPELINE_STAGE_HOST_BIT, 0, 1, &m, 0, NULL, 0, NULL);
    TRY(vkEndCommandBuffer(card.list));
    card.writing = 0;
    VkSubmitInfo s = { .sType = VK_STRUCTURE_TYPE_SUBMIT_INFO, .commandBufferCount = 1, .pCommandBuffers = &card.list };
    TRY(vkQueueSubmit(card.queue, 1, &s, card.fence));
    TRY(vkWaitForFences(card.device, 1, &card.fence, 1, (uint64_t)milliseconds * 1000000));
    TRY(vkResetFences(card.device, 1, &card.fence));
    card.desk_used = 0;
    return 0;
}
enum { PATIENCE = 20000 };

static int32_t make_part(int32_t room, uint64_t at, uint64_t size) {
    if (card.part_count == MOST_PARTS) return failed("parts", 0);
    if (size > card.widest) return failed("too large", 0);
    card.parts[card.part_count] = (Part){ room, at, size };
    return card.part_count++;
}

// What is wrong here goes to the processor like a failure of the card, and never reads beside the table.
static int is_part(int32_t n) { return n >= 0 && n < card.part_count; }

// Room on the card for `bytes`, or with `here` where this program can write and read it. The answer is its number.
int32_t opl_card_room(uint64_t bytes, int32_t here) {
    if (card.broken || !card.device) return -1;
    bytes = ALIGNED(bytes ? bytes : 4);
    if (here) { int32_t r = make_room(bytes, 1); return r < 0 ? r : make_part(r, 0, bytes); }
    // A card gives out memory only a few thousand times, so small tables share.
    int32_t r = card.room_count - 1;
    while (r >= 0 && (card.rooms[r].mapped || card.rooms[r].size - card.rooms[r].used < bytes)) r--;
    if (r < 0) r = make_room(bytes > CHUNK ? bytes : CHUNK, 0);
    if (r < 0) return r;
    uint64_t at = card.rooms[r].used;
    card.rooms[r].used += bytes;
    return make_part(r, at, bytes);
}

// Copies between rooms, after all that was asked for before.
int32_t opl_card_copy(int32_t from, uint64_t from_at, int32_t to, uint64_t to_at, uint64_t bytes) {
    if (!is_part(from) || !is_part(to)) return failed("copy", 0);
    if (begin() < 0) return -1;
    const Part a = card.parts[from], b = card.parts[to];
    if (from_at + bytes > a.size || to_at + bytes > b.size) return failed("copy", 0);
    settle();
    VkBufferCopy c = { a.at + from_at, b.at + to_at, bytes };
    my_vkCmdCopyBuffer(card.list, card.rooms[a.room].buffer, card.rooms[b.room].buffer, 1, &c);
    card.dirty = 1;
    return 0;
}

// Writes `count` things of `each` bytes to a room. What lies here is written at once, the rest in its turn.
int32_t opl_card_put(uint32_t each, int32_t to, uint64_t at, const uint8_t *from, size_t count) {
    if (card.broken) return -1;
    if (!is_part(to)) return failed("put", 0);
    const Part p = card.parts[to];
    uint64_t left = (uint64_t)count * each;
    if (at + left > p.size) return failed("put", 0);
    if (card.rooms[p.room].mapped) { memcpy(card.rooms[p.room].mapped + p.at + at, from, left); return 0; }
    while (left > 0) {
        if (card.desk_used == DESK && opl_card_go(PATIENCE) < 0) return -1;
        if (begin() < 0) return -1;
        uint64_t n = DESK - card.desk_used;
        if (n > left) n = left;
        memcpy(card.rooms[card.desk].mapped + card.desk_used, from, n);
        settle();
        VkBufferCopy c = { card.desk_used, p.at + at, n };
        my_vkCmdCopyBuffer(card.list, card.rooms[card.desk].buffer, card.rooms[p.room].buffer, 1, &c);
        card.dirty = 1;
        // Copies want multiples of four to begin at.
        card.desk_used += (n + 3) & ~(uint64_t)3; at += n; from += n; left -= n;
    }
    return 0;
}

// Reads from a room that lies here.
int32_t opl_card_get(uint32_t each, int32_t from, uint64_t at, uint8_t *to, size_t count) {
    if (card.broken) return -1;
    if (!is_part(from)) return failed("get", 0);
    const Part p = card.parts[from];
    if (!card.rooms[p.room].mapped || at + (uint64_t)count * each > p.size) return failed("get", 0);
    memcpy(to, card.rooms[p.room].mapped + p.at + at, (size_t)count * each);
    // Only answers are read back, and they are 32-bit floats. The largest exponent stands for what is no number.
    uint32_t odd = 0;
    for (size_t i = 0; i < count; i++) { uint32_t bits; memcpy(&bits, to + i * 4, 4); odd |= (bits & 0x7f800000u) == 0x7f800000u; }
    return odd ? failed("no number", 0) : 0;
}

static int32_t ready_program(int32_t which) {
    if (which < 0 || (uint32_t)which >= opl_card_program_count || which >= MOST_PROGRAMS) return failed("program", which);
    if (card.programs[which]) return 0;
    VkShaderModuleCreateInfo m = { .sType = VK_STRUCTURE_TYPE_SHADER_MODULE_CREATE_INFO, .codeSize = opl_card_program_sizes[which], .pCode = opl_card_programs[which] };
    VkShaderModule module;
    TRY(vkCreateShaderModule(card.device, &m, NULL, &module));
    VkComputePipelineCreateInfo c = { .sType = VK_STRUCTURE_TYPE_COMPUTE_PIPELINE_CREATE_INFO, .stage = { .sType = VK_STRUCTURE_TYPE_PIPELINE_SHADER_STAGE_CREATE_INFO, .stage = VK_SHADER_STAGE_COMPUTE_BIT, .module = module, .pName = "main" }, .layout = card.layout };
    VkResult r = my_vkCreateComputePipelines(card.device, NULL, 1, &c, NULL, &card.programs[which]);
    my_vkDestroyShaderModule(card.device, module, NULL);
    return r == VK_SUCCESS ? 0 : failed("vkCreateComputePipelines", r);
}

// The card remembers which rooms go together, so a step that comes again costs almost nothing to ask for.
static VkDescriptorSet set_for(const int32_t *parts) {
    uint32_t h = 2166136261u;
    for (int i = 0; i < SLOTS; i++) h = (h ^ (uint32_t)parts[i]) * 16777619u;
    for (;;) {
        uint32_t at = (h ^ h >> 15) % (MOST_SETS * 2);
        for (; card.table[at]; at = (at + 1) % (MOST_SETS * 2)) if (!memcmp(card.sets[card.table[at] - 1].parts, parts, sizeof card.sets[0].parts)) return card.sets[card.table[at] - 1].set;
        if (card.set_count < MOST_SETS) {
            Set *s = &card.sets[card.set_count];
            VkDescriptorSetAllocateInfo a = { .sType = VK_STRUCTURE_TYPE_DESCRIPTOR_SET_ALLOCATE_INFO, .descriptorPool = card.pool, .descriptorSetCount = 1, .pSetLayouts = &card.slots };
            VkResult r = my_vkAllocateDescriptorSets(card.device, &a, &s->set);
            if (r != VK_SUCCESS) { failed("vkAllocateDescriptorSets", r); return NULL; }
            VkDescriptorBufferInfo where[SLOTS]; VkWriteDescriptorSet w[SLOTS];
            for (uint32_t i = 0; i < SLOTS; i++) {
                const Part p = card.parts[parts[i]];
                where[i] = (VkDescriptorBufferInfo){ card.rooms[p.room].buffer, p.at, p.size };
                w[i] = (VkWriteDescriptorSet){ .sType = VK_STRUCTURE_TYPE_WRITE_DESCRIPTOR_SET, .dstSet = s->set, .dstBinding = i, .descriptorCount = 1, .descriptorType = VK_DESCRIPTOR_TYPE_STORAGE_BUFFER, .pBufferInfo = &where[i] };
            }
            my_vkUpdateDescriptorSets(card.device, SLOTS, w, 0, NULL);
            memcpy(s->parts, parts, sizeof s->parts);
            card.table[at] = ++card.set_count;
            return s->set;
        }
        // All are taken: what was asked for with them is done first, then they start anew.
        if (opl_card_go(PATIENCE) < 0 || my_vkResetDescriptorPool(card.device, card.pool, 0) != VK_SUCCESS || begin() < 0) return NULL;
        card.set_count = 0;
        memset(card.table, 0, sizeof card.table);
    }
}

// Asks for one program to run over rooms, `across` by `down` by `heads` groups of it. `apart`: it needs nothing that was asked for since the last one
// that did not say so, and may run beside that.
int32_t opl_card_do(int32_t which, int32_t apart, const int32_t *rooms, size_t room_count, const uint32_t *words, size_t word_count, uint32_t across, uint32_t down, uint32_t heads) {
    if (begin() < 0 || ready_program(which) < 0) return -1;
    if (room_count == 0 || room_count > SLOTS || word_count > MOST_WORDS) return failed("do", which);
    if (across > 65535 || down > 65535 || heads > 65535) return failed("groups", which);
    int32_t parts[SLOTS];
    for (size_t i = 0; i < SLOTS; i++) {
        parts[i] = i < room_count && rooms[i] >= 0 ? rooms[i] : rooms[0];
        if (!is_part(parts[i])) return failed("do", which);
    }
    VkDescriptorSet set = set_for(parts);
    if (!set) return -1;
    if (!apart) settle();
    my_vkCmdBindPipeline(card.list, VK_PIPELINE_BIND_POINT_COMPUTE, card.programs[which]);
    my_vkCmdBindDescriptorSets(card.list, VK_PIPELINE_BIND_POINT_COMPUTE, card.layout, 0, 1, &set, 0, NULL);
    my_vkCmdPushConstants(card.list, card.layout, VK_SHADER_STAGE_COMPUTE_BIT, 0, (uint32_t)word_count * 4, words);
    my_vkCmdDispatch(card.list, across, down, heads);
    card.dirty = 1;
    return 0;
}
#else
// Macs have no Vulkan of their own.
int32_t opl_card_why(uint8_t *out, size_t room) { const char *t = "no Vulkan"; size_t n = 0; while (t[n] && n < room) { out[n] = (uint8_t)t[n]; n++; } return (int32_t)n; }
int32_t opl_card_close(void) { return 0; }
int32_t opl_card_open(int32_t software, uint8_t *name, size_t room) { (void)software; (void)name; (void)room; return -1; }
int32_t opl_card_go(uint32_t milliseconds) { (void)milliseconds; return -1; }
int32_t opl_card_room(uint64_t bytes, int32_t here) { (void)bytes; (void)here; return -1; }
int32_t opl_card_copy(int32_t from, uint64_t from_at, int32_t to, uint64_t to_at, uint64_t bytes) { (void)from; (void)from_at; (void)to; (void)to_at; (void)bytes; return -1; }
int32_t opl_card_put(uint32_t each, int32_t to, uint64_t at, const uint8_t *from, size_t count) { (void)each; (void)to; (void)at; (void)from; (void)count; return -1; }
int32_t opl_card_get(uint32_t each, int32_t from, uint64_t at, uint8_t *to, size_t count) { (void)each; (void)from; (void)at; (void)to; (void)count; return -1; }
int32_t opl_card_do(int32_t which, int32_t apart, const int32_t *rooms, size_t room_count, const uint32_t *words, size_t word_count, uint32_t across, uint32_t down, uint32_t heads) { (void)which; (void)apart; (void)rooms; (void)room_count; (void)words; (void)word_count; (void)across; (void)down; (void)heads; return -1; }
#endif
