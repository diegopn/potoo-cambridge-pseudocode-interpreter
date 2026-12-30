// The supported platforms use downward-growing thread stacks.
#[derive(Clone, Copy)]
pub(in crate::implementation) struct Bounds {
    bottom: usize,
    top: usize,
}

#[cfg(target_os = "linux")]
pub(in crate::implementation) fn current_stack_bounds() -> Option<Bounds> {
    use std::mem::MaybeUninit;
    use std::ptr;

    // pthread_getattr_np initializes the attributes for the current thread.
    unsafe {
        let mut attributes = MaybeUninit::uninit();
        if libc::pthread_getattr_np(libc::pthread_self(), attributes.as_mut_ptr()) != 0 {
            return None;
        }
        let mut attributes = attributes.assume_init();
        let mut bottom = ptr::null_mut();
        let mut size = 0;
        let result = libc::pthread_attr_getstack(&attributes, &mut bottom, &mut size);
        libc::pthread_attr_destroy(&mut attributes);
        let bottom = bottom as usize;
        let top = bottom.checked_add(size)?;
        (result == 0 && bottom != 0 && bottom < top).then_some(Bounds { bottom, top })
    }
}

#[cfg(target_os = "macos")]
pub(in crate::implementation) fn current_stack_bounds() -> Option<Bounds> {
    // The Apple API returns the high address and the stack size.
    unsafe {
        let thread = libc::pthread_self();
        let top = libc::pthread_get_stackaddr_np(thread) as usize;
        let size = libc::pthread_get_stacksize_np(thread);
        let bottom = top.checked_sub(size)?;
        (bottom != 0 && bottom < top).then_some(Bounds { bottom, top })
    }
}

#[cfg(target_os = "windows")]
pub(in crate::implementation) fn current_stack_bounds() -> Option<Bounds> {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetCurrentThreadStackLimits(low: *mut usize, high: *mut usize);
    }

    let (mut bottom, mut top) = (0, 0);
    // Windows fills both bounds for the current thread.
    unsafe { GetCurrentThreadStackLimits(&mut bottom, &mut top) };
    (bottom != 0 && bottom < top).then_some(Bounds { bottom, top })
}

#[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
pub(in crate::implementation) fn current_stack_bounds() -> Option<Bounds> {
    None
}

#[inline(never)]
pub(in crate::implementation) fn has_space(bounds: Option<Bounds>) -> bool {
    // Leave room for the next call's arguments and error handling in debug builds.
    const RESERVE: usize = 64 * 1024;
    let marker = 0_u8;
    let current = std::ptr::addr_of!(marker) as usize;
    bounds.is_some_and(|bounds| {
        current < bounds.top && current.saturating_sub(bounds.bottom) >= RESERVE
    })
}
