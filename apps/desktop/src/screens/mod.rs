//! Fills the screens from the core. Layout, wording and navigation live in `ui/`.

#[cfg(test)]
mod tests;

use slint::ComponentHandle as _;

use crate::core::Core;
use crate::ui::{AppInfo, MainWindow};

pub fn connect(window: &MainWindow, core: &Core) {
    window
        .global::<AppInfo>()
        .set_version(core.version().into());
}
