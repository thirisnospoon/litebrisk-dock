//! Memory the program is done with.

use windows::Win32::System::Memory::{HeapOptimizeResources, HeapSetInformation};
use windows::Win32::System::SystemServices::{
    HEAP_OPTIMIZE_RESOURCES_CURRENT_VERSION, HEAP_OPTIMIZE_RESOURCES_INFORMATION,
};

/// Gives Windows back what the heaps hold of freed memory. For after something large has
/// closed: the heaps keep such memory for the next request otherwise.
pub fn give_back_freed() {
    let information = HEAP_OPTIMIZE_RESOURCES_INFORMATION {
        Version: HEAP_OPTIMIZE_RESOURCES_CURRENT_VERSION,
        Flags: 0,
    };
    // SAFETY: no heap means all of the process; the information is initialized and of the size
    // given. It frees no block in use, and if it fails the memory stays with the heaps.
    let _ = unsafe {
        HeapSetInformation(
            None,
            HeapOptimizeResources,
            Some((&raw const information).cast()),
            size_of::<HEAP_OPTIMIZE_RESOURCES_INFORMATION>(),
        )
    };
}
