//! The laptop's lid: whether it is closed, and a last look at it before the Mac sleeps.
//!
//! Closing the lid sleeps the Mac within a second or two, sooner than the keep-awake tick may
//! come round, so a wake scheduled while it was open would still go off in a bag. macOS tells
//! us it is about to sleep and waits for our answer (30 s at most): `wake::before_sleep` takes
//! the wake back in between.
use crate::daemon::Daemon;
use core_foundation::base::{CFType, CFTypeRef, TCFType};
use core_foundation::boolean::CFBoolean;
use core_foundation::dictionary::CFMutableDictionaryRef;
use core_foundation::runloop::{CFRunLoop, CFRunLoopSource, CFRunLoopSourceRef, kCFRunLoopDefaultMode};
use core_foundation::string::{CFString, CFStringRef};
use std::ffi::{c_char, c_void};
use std::sync::{Arc, Weak};

type PowerCallback = extern "C" fn(*mut c_void, u32, u32, *mut c_void);

#[link(name = "IOKit", kind = "framework")]
unsafe extern "C" {
    fn IOServiceMatching(name: *const c_char) -> CFMutableDictionaryRef;
    fn IOServiceGetMatchingService(main_port: u32, matching: CFMutableDictionaryRef) -> u32;
    fn IORegistryEntryCreateCFProperty(entry: u32, key: CFStringRef, allocator: *const c_void, options: u32) -> CFTypeRef;
    fn IOObjectRelease(object: u32) -> i32;
    fn IORegisterForSystemPower(refcon: *mut c_void, port: *mut *mut c_void, callback: PowerCallback, notifier: *mut u32) -> u32;
    fn IONotificationPortGetRunLoopSource(port: *mut c_void) -> CFRunLoopSourceRef;
    fn IOAllowPowerChange(root: u32, id: isize) -> i32;
}

/// kIOMessageCanSystemSleep: idle sleep, may we? Unanswered it waits 30 s.
const CAN_SLEEP: u32 = 0xe000_0270;
/// kIOMessageSystemWillSleep: it is going to sleep once we answer.
const WILL_SLEEP: u32 = 0xe000_0280;

/// The lid is closed. False on a Mac without one.
pub fn closed() -> bool {
    unsafe {
        let root = IOServiceGetMatchingService(0, IOServiceMatching(c"IOPMrootDomain".as_ptr()));
        if root == 0 {
            return false;
        }
        let key = CFString::from_static_string("AppleClamshellState");
        let v = IORegistryEntryCreateCFProperty(root, key.as_concrete_TypeRef(), std::ptr::null(), 0);
        IOObjectRelease(root);
        !v.is_null() && CFType::wrap_under_create_rule(v).downcast::<CFBoolean>().is_some_and(bool::from)
    }
}

struct Watch {
    root: u32,
    d: Weak<Daemon>,
}

/// Call `wake::before_sleep` each time the Mac is about to sleep, for as long as this process
/// lives.
pub fn watch(d: &Arc<Daemon>) {
    let d = Arc::downgrade(d);
    let _ = std::thread::Builder::new().name("sleep-watch".into()).spawn(move || unsafe {
        let w = Box::into_raw(Box::new(Watch { root: 0, d }));
        let (mut port, mut notifier) = (std::ptr::null_mut(), 0);
        let root = IORegisterForSystemPower(w.cast(), &mut port, on_power, &mut notifier);
        if root == 0 {
            eprintln!("midnad: can't watch for the Mac going to sleep");
            drop(Box::from_raw(w));
            return;
        }
        // Callbacks only come from the run loop below, on this thread.
        (*w).root = root;
        let source = CFRunLoopSource::wrap_under_get_rule(IONotificationPortGetRunLoopSource(port));
        CFRunLoop::get_current().add_source(&source, kCFRunLoopDefaultMode);
        CFRunLoop::run_current();
    });
}

extern "C" fn on_power(refcon: *mut c_void, _service: u32, message: u32, id: *mut c_void) {
    let w = unsafe { &*refcon.cast::<Watch>() };
    if message == WILL_SLEEP
        && let Some(d) = w.d.upgrade()
    {
        // A panic must not cross into C, nor keep the Mac from sleeping.
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| crate::wake::before_sleep(&d)));
    }
    if matches!(message, CAN_SLEEP | WILL_SLEEP) {
        unsafe { IOAllowPowerChange(w.root, id as isize) };
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn reads_this_macs_lid_without_crashing() {
        super::closed();
    }
}
