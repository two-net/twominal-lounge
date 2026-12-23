//! Keeps the system from slowing down this app while it is behind others.

#[cfg(target_os = "macos")]
mod system {
    use objc2::rc::Retained;
    use objc2::runtime::{NSObjectProtocol, ProtocolObject};
    use objc2_foundation::{NSActivityOptions, NSProcessInfo, NSString};

    /// This app is as fast as in front for as long as this is around.
    pub struct Awake(Retained<ProtocolObject<dyn NSObjectProtocol>>);

    // SAFETY: It is only kept to end the activity, which can be done from any thread.
    unsafe impl Send for Awake {}

    pub fn stay_awake(reason: &str) -> Awake {
        let options = NSActivityOptions::UserInitiatedAllowingIdleSystemSleep
            | NSActivityOptions::LatencyCritical;
        let reason = NSString::from_str(reason);
        Awake(NSProcessInfo::processInfo().beginActivityWithOptions_reason(options, &reason))
    }

    impl Drop for Awake {
        fn drop(&mut self) {
            // SAFETY: This is what the activity began with, and it only ends once.
            unsafe { NSProcessInfo::processInfo().endActivity(&self.0) };
        }
    }
}

#[cfg(windows)]
mod system {
    /// Windows does not slow down this app behind others, so there is nothing to do.
    pub struct Awake;

    pub fn stay_awake(_reason: &str) -> Awake {
        Awake
    }
}

#[cfg(target_os = "macos")]
pub use system::Awake;
pub use system::stay_awake;
