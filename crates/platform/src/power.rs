use crate::{Listener, Subscription};

/// Where the device takes its power from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PowerSource {
    /// Plugged in, or a device without a battery.
    External,
    /// Running on battery.
    Battery,
    /// The platform cannot tell.
    Unknown,
}

/// Power conditions that decide when heavy background work may run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PowerState {
    pub source: PowerSource,
    /// Charge from 0 to 100, if there is a battery and the platform reports it.
    pub battery_percent: Option<u8>,
    /// True when the user or the system turned on a battery saver or low power mode.
    pub saver: bool,
}

/// Reports power changes.
pub trait Power: Send + Sync {
    /// The state now. Must return quickly.
    fn current(&self) -> PowerState;

    /// Calls `listener` after each change until the subscription is dropped. Calls can come from any thread, so the
    /// listener must not block.
    fn subscribe(&self, listener: Listener<PowerState>) -> Subscription;
}
