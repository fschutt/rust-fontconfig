//! Scheduling priority of the threads of a scan.
//!
//! A scan without a manifest reads and parses every font while the app builds its first frame.
//! The builders wait for the disk most of the time and compute for the rest.
//! At a lower priority than the app's threads, they take the processor only where the app leaves it.

/// Lowers the scheduling priority of the calling thread, so that the scheduler prefers the other threads of the process.
///
/// - Linux and Android: nice value 19.
/// - macOS and iOS: the utility quality of service class.
/// - Windows: below normal.
/// - Other targets: no effect.
///
/// A request the system refuses is ignored. The thread keeps its priority.
pub(crate) fn lower_current_thread() {
    #[cfg(any(target_os = "linux", target_os = "android"))]
    {
        extern "C" {
            fn setpriority(which: i32, who: u32, prio: i32) -> i32;
        }
        // A thread has its own nice value. `who` 0 selects the calling thread.
        const PRIO_PROCESS: i32 = 0;
        // The lowest value. With nice 10, eight builders together weigh about as much as the app's thread.
        const NICE: i32 = 19;
        // SAFETY: a system call with integers. It changes the scheduling parameters of the calling thread only.
        unsafe {
            setpriority(PRIO_PROCESS, 0, NICE);
        }
    }
    #[cfg(any(target_os = "macos", target_os = "ios"))]
    {
        extern "C" {
            fn pthread_set_qos_class_self_np(qos_class: u32, relative_priority: i32) -> i32;
        }
        const QOS_CLASS_UTILITY: u32 = 0x11;
        // SAFETY: a call with integers. It changes the quality of service class of the calling thread only.
        unsafe {
            pthread_set_qos_class_self_np(QOS_CLASS_UTILITY, 0);
        }
    }
    #[cfg(windows)]
    {
        extern "system" {
            fn GetCurrentThread() -> *mut core::ffi::c_void;
            fn SetThreadPriority(thread: *mut core::ffi::c_void, priority: i32) -> i32;
        }
        const THREAD_PRIORITY_BELOW_NORMAL: i32 = -1;
        // SAFETY: `GetCurrentThread` returns a pseudo handle of the calling thread, valid for this call.
        // `SetThreadPriority` changes the priority of that thread only.
        unsafe {
            SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL);
        }
    }
}
