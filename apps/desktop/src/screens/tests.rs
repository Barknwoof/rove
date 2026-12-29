//! Drives the real window through its accessibility tree and with key events, without a display.

use i_slint_backend_testing::{AccessibleRole, ElementHandle, ElementQuery, init_no_event_loop};
use slint::platform::{Key, WindowEvent};
use slint::{ComponentHandle as _, Model as _, SharedString};

use super::connect;
use crate::core::Core;
use crate::ui::{Appearance, MainWindow, Section, Sections, ThemeChoice, Tokens};

fn open() -> MainWindow {
    init_no_event_loop();
    let window = MainWindow::new().unwrap();
    connect(&window, &Core::start());
    window.show().unwrap();
    window
}

fn with_role(window: &MainWindow, role: AccessibleRole) -> Vec<ElementHandle> {
    ElementQuery::from_root(window)
        .match_accessible_role(role)
        .find_all()
}

fn labels(elements: &[ElementHandle]) -> Vec<SharedString> {
    elements
        .iter()
        .map(|element| element.accessible_label().unwrap())
        .collect()
}

/// The name of the screen that is showing.
fn screen(window: &MainWindow) -> SharedString {
    let screens = with_role(window, AccessibleRole::Main);
    assert_eq!(screens.len(), 1, "exactly one screen is showing");
    screens[0].accessible_label().unwrap()
}

fn press(window: &MainWindow, key: Key) {
    let text = SharedString::from(key);
    for event in [
        WindowEvent::KeyPressed { text: text.clone() },
        WindowEvent::KeyReleased { text },
    ] {
        window.window().dispatch_event(event);
    }
    // Lets change handlers and new elements settle.
    i_slint_backend_testing::mock_elapsed_time(std::time::Duration::from_millis(1));
}

fn has_label(window: &MainWindow, label: &str) -> bool {
    ElementHandle::find_by_accessible_label(window, label)
        .next()
        .is_some()
}

#[test]
fn every_section_is_listed_and_opens_its_own_screen() {
    let window = open();
    let entries = with_role(&window, AccessibleRole::ListItem);
    let titles: Vec<_> = window
        .global::<Sections>()
        .get_all()
        .iter()
        .map(|info| info.title)
        .collect();
    assert_eq!(titles.len(), 15);
    assert_eq!(labels(&entries), titles);

    for (index, entry) in entries.iter().enumerate() {
        entry.invoke_accessible_default_action();
        assert_eq!(screen(&window), titles[index]);
        assert_eq!(entry.accessible_item_index(), Some(index));
        assert_eq!(entry.accessible_item_count(), Some(titles.len()));
        let selected: Vec<_> = entries
            .iter()
            .filter(|entry| entry.accessible_item_selected() == Some(true))
            .cloned()
            .collect();
        assert_eq!(labels(&selected), [titles[index].clone()]);
    }
}

#[test]
fn the_keyboard_reaches_every_section_and_the_content() {
    let window = open();
    let count = window.global::<Sections>().get_all().row_count();
    press(&window, Key::Tab);
    let mut seen = vec![screen(&window)];
    for _ in 1..count {
        press(&window, Key::DownArrow);
        seen.push(screen(&window));
    }
    assert_eq!(seen, labels(&with_role(&window, AccessibleRole::ListItem)));
    press(&window, Key::DownArrow);
    assert_eq!(screen(&window), "Home", "the list wraps around");

    press(&window, Key::UpArrow);
    press(&window, Key::UpArrow);
    assert_eq!(screen(&window), "Settings");
    // One Tab leaves the sidebar, and the arrows then change the theme.
    press(&window, Key::Tab);
    press(&window, Key::RightArrow);
    let appearance = window.global::<Appearance>();
    assert_eq!(appearance.get_theme(), ThemeChoice::Light);
    assert!(!window.global::<Tokens>().get_dark());
    press(&window, Key::RightArrow);
    assert_eq!(appearance.get_theme(), ThemeChoice::Dark);
    assert!(window.global::<Tokens>().get_dark());
    // Back to the system, which has no preference here and so is light.
    press(&window, Key::RightArrow);
    assert_eq!(appearance.get_theme(), ThemeChoice::System);
    assert!(!window.global::<Tokens>().get_dark());
}

#[test]
fn every_accent_can_be_chosen_under_its_own_name() {
    let window = open();
    window.global::<Sections>().set_current(Section::Settings);
    let tokens = window.global::<Tokens>();
    let accents: Vec<_> = tokens.get_accents().iter().collect();
    let choices = with_role(&window, AccessibleRole::RadioButton);
    // The three themes come first.
    assert_eq!(choices.len(), 3 + accents.len());
    for (choice, accent) in choices[3..].iter().zip(accents) {
        choice.invoke_accessible_default_action();
        assert_eq!(tokens.get_accent_choice(), accent);
        assert_eq!(choice.accessible_checked(), Some(true));
        let name = choice.accessible_label().unwrap().to_lowercase();
        assert_eq!(name, format!("{accent:?}").to_lowercase());
    }
}

/// A condition of the royalty-free Slint licence (docs/LICENSING.md section 4).
#[test]
fn about_shows_the_slint_widget_and_the_version() {
    let window = open();
    assert!(!has_label(&window, "#MadeWithSlint"));
    ElementHandle::find_by_accessible_label(&window, "About")
        .next()
        .expect("About is in the top-level navigation")
        .invoke_accessible_default_action();
    assert!(has_label(&window, "#MadeWithSlint"));
    assert!(has_label(
        &window,
        concat!("Version ", env!("CARGO_PKG_VERSION"))
    ));
}

#[test]
fn everything_that_can_be_pressed_has_a_name() {
    let window = open();
    for info in window.global::<Sections>().get_all().iter() {
        window.global::<Sections>().set_current(info.section);
        for role in [
            AccessibleRole::Button,
            AccessibleRole::ListItem,
            AccessibleRole::RadioButton,
        ] {
            for element in with_role(&window, role) {
                assert!(!element.accessible_label().unwrap_or_default().is_empty());
            }
        }
    }
}
