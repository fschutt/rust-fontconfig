//! The scheduling priority of the threads of a scan.
//!
//! A scan of a machine that finds no manifest reads and parses every font while the app builds its first frame. Its builders wait
//! for the disk most of the time (that is why more of them make a cold scan faster) and compute for the rest. At a lower priority
//! than the app's own threads they take the processor only where the app leaves it.

/// Lowers the scheduling priority of the calling thread: the scheduler prefers the other threads of the process.
///
/// Linux and Android: the lowest nice value (19) for the thread (a thread has its own: `setpriority` of "process" 0 is the calling thread).
/// macOS and iOS: the utility quality of service class (work the user is aware of and does not wait for). Windows: below normal.
/// Other targets: nothing happens. A request the system refuses is ignored: the thread keeps the priority it had.
pub(crate) fn lower_current_thread() {
    #[cfg(any(target_os = "linux", target_os = "android"))]
    {
        extern "C" {
            fn setpriority(which: i32, who: u32, prio: i32) -> i32;
        }
        const PRIO_PROCESS: i32 = 0;
        // The lowest: with nice 10 (a weight a ninth of the app's thread) eight builders together weigh as much as the thread
        // they should leave the processor to.
        const NICE: i32 = 19;
        // SAFETY: a plain system call with integers: it changes the scheduling parameters of the calling thread only.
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
        // SAFETY: a plain call with integers: it changes the quality of service class of the calling thread only.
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
        // SAFETY: `GetCurrentThread` is a pseudo handle of the calling thread, valid for this call; the call changes that
        // thread's priority only.
        unsafe {
            SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL);
        }
    }
}
