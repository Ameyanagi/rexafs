// Only for the disposable macOS diagnostic binary. Never linked in the app.
#include <mach/mach.h>
#include <malloc/malloc.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>

void sample_heap(uint64_t attempts, size_t cached, double elapsed) {
    task_vm_info_data_t vm = {0};
    mach_msg_type_number_t count = TASK_VM_INFO_COUNT;
    kern_return_t ok = task_info(mach_task_self(), TASK_VM_INFO, (task_info_t)&vm, &count);
    if (ok != KERN_SUCCESS || count < TASK_VM_INFO_REV1_COUNT)
        abort();
    malloc_statistics_t stats = {0};
    malloc_zone_statistics(NULL, &stats);
    fprintf(stderr, "memory,%llu,%.5f,%zu,%u,%zu,%zu,%zu,%llu,%llu,%llu\n",
        (unsigned long long)attempts, elapsed, cached, stats.blocks_in_use,
        stats.size_in_use, stats.size_allocated, stats.max_size_in_use,
        (unsigned long long)vm.resident_size, (unsigned long long)vm.resident_size_peak,
        (unsigned long long)vm.phys_footprint);
}
