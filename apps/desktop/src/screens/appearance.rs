//! Theme and accent: restored at start, stored when the user chooses.

use std::rc::Rc;

use rove_types::config::{Accent, AppearanceConfig, Theme};
use slint::ComponentHandle as _;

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
        let saved = core.save_appearance(chosen(&window));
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
