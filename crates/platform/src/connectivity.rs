use crate::{Listener, Subscription};

/// The operating system's view of the network. It says nothing about whether a given music server can be reached.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NetworkState {
    /// No usable network.
    Offline,
    /// Some network is up. `metered` is true when the system says that data costs money or is limited, or when the
    /// user asked for low data use.
    Online { metered: bool },
    /// The platform cannot tell. Callers should try the network rather than assume it is down.
    Unknown,
}

/// Reports network changes.
pub trait Connectivity: Send + Sync {
    /// The state now. Must return quickly, without network access.
    fn current(&self) -> NetworkState;

    /// Calls `listener` after each change until the subscription is dropped. The first call is for the first change,
    /// not for the present state. Calls can come from any thread, so the listener must not block.
    fn subscribe(&self, listener: Listener<NetworkState>) -> Subscription;
}
