//! Theme and accent: restored at start, stored when the user chooses.

use std::rc::Rc;

use rove_types::config::{Accent, AppearanceConfig, Theme};
use slint::ComponentHandle as _;
use slint::winit_030::WinitWindowAccessor as _;
use slint::winit_030::winit::window::Theme as BarTheme;

use super::Spawn;
use crate::core::Core;
use crate::ui::{Appearance, MainWindow, ThemeChoice, Tokens};

/// In the order of `Tokens.accents`, which a test checks.
pub const ACCENTS: [Accent; 7] = [
    Accent::Ember,
    Accent::Amber,
    Accent::Moss,
    Accent::Tide,
    Accent::Iris,
    Accent::Rose,
    Accent::Ink,
];

pub fn connect(window: &MainWindow, core: &Rc<Core>, spawn: Spawn) {
    let stored = core.appearance();
    let appearance = window.global::<Appearance>();
    appearance.invoke_restore(match stored.theme {
        Theme::System => ThemeChoice::System,
        Theme::Light => ThemeChoice::Light,
        Theme::Dark => ThemeChoice::Dark,
    });
    title_bar(window, stored.theme, spawn);
    let place = ACCENTS.iter().position(|accent| *accent == stored.accent);
    window
        .global::<Tokens>()
        .set_accent_index(place.map_or(0, |place| place as i32));

    let weak = window.as_weak();
    let core = Rc::clone(core);
    appearance.on_chosen(move || {
        let Some(window) = weak.upgrade() else {
            return;
        };
        let appearance = chosen(&window);
        title_bar(&window, appearance.theme, spawn);
        let saved = core.save_appearance(appearance);
        let weak = weak.clone();
        spawn(Box::pin(async move {
            let result = saved.await;
            if let Err(error) = &result {
                tracing::error!(%error, "the appearance could not be stored");
            }
            if let Some(window) = weak.upgrade() {
                let appearance = window.global::<Appearance>();
                appearance.set_save_failed(result.is_err());
            }
        }));
    });
}

/// Gives the title bar the theme of the window. Elsewhere than on macOS it is left to the system.
fn title_bar(window: &MainWindow, theme: Theme, spawn: Spawn) {
    if !cfg!(target_os = "macos") {
        return;
    }
    let weak = window.as_weak();
    spawn(Box::pin(async move {
        let Some(window) = weak.upgrade() else {
            return;
        };
        // At the start the system's window does not exist yet.
        let Ok(bar) = window.window().winit_window().await else {
            return;
        };
        match theme {
            Theme::Light => bar.set_theme(Some(BarTheme::Light)),
            Theme::Dark => bar.set_theme(Some(BarTheme::Dark)),
            Theme::System => {
                bar.set_theme(None);
                // Slint does not hear of a change of the system's theme while the bar has its own. Going through the
                // other theme makes the system announce its theme again.
                let other = match bar.theme() {
                    Some(BarTheme::Dark) => BarTheme::Light,
                    _ => BarTheme::Dark,
                };
                bar.set_theme(Some(other));
                bar.set_theme(None);
            }
        }
    }));
}

fn chosen(window: &MainWindow) -> AppearanceConfig {
    let index = window.global::<Tokens>().get_accent_index();
    let accent = usize::try_from(index).ok().and_then(|i| ACCENTS.get(i));
    AppearanceConfig {
        theme: match window.global::<Appearance>().get_theme() {
            ThemeChoice::System => Theme::System,
            ThemeChoice::Light => Theme::Light,
            ThemeChoice::Dark => Theme::Dark,
        },
        accent: accent.copied().unwrap_or_default(),
    }
}
