//! Opening, failing, saving and closing.

use rove_platform::SecretStoreError;

use super::*;

#[test]
fn theme_and_accent_survive_a_restart() {
    let folder = Rc::new(tempfile::tempdir().unwrap());
    let window = open_in(&folder);
    let appearance = window.global::<Appearance>();
    // Quickly one after the other, as with the arrow keys. The last one counts.
    appearance.invoke_choose_theme(ThemeChoice::Light);
    appearance.invoke_choose_theme(ThemeChoice::Dark);
    window.global::<Tokens>().set_accent_index(3);
    appearance.invoke_chosen();
    // The tasks that would report the result never run, as when the window is closed at once.
    drop(window);
    drop(TASKS.take());

    let window = open_in(&folder);
    assert_eq!(window.core().appearance().accent, Accent::Tide);
    assert_eq!(window.global::<Appearance>().get_theme(), ThemeChoice::Dark);
    assert!(window.global::<Tokens>().get_dark());
    assert_eq!(window.global::<Tokens>().get_accent_index(), 3);
}

#[test]
fn a_choice_that_cannot_be_stored_is_reported() {
    let window = open();
    window.global::<Sections>().set_current(Section::Settings);
    settle();
    let text = "Your last choice could not be saved. It lasts until you close Rove.";
    window
        .global::<Appearance>()
        .invoke_choose_theme(ThemeChoice::Dark);
    settle();
    assert!(!has_label(&window, text));
    window.core().close();
    window
        .global::<Appearance>()
        .invoke_choose_theme(ThemeChoice::Light);
    settle();
    assert!(has_label(&window, text));
}

fn failed_start(open: impl FnOnce() -> Result<Core, StartError> + Send + 'static) -> MainWindow {
    init_backend();
    let window = MainWindow::new().unwrap();
    let screens = connect(&window, Startup::with(open), |_| {});
    while matches!(&*screens.state.borrow(), State::Opening { .. }) {
        std::thread::sleep(Duration::from_millis(5));
        screens.poll();
    }
    window.show().unwrap();
    settle();
    assert_eq!(window.global::<App>().get_stage(), Stage::Failed);
    window
}

#[test]
fn a_failed_start_says_why_and_offers_to_close() {
    let folder = Rc::new(tempfile::tempdir().unwrap());
    std::fs::write(
        folder.path().join("rove.db"),
        "this is no database, only a text file",
    )
    .unwrap();
    let path = folder.path().to_owned();
    let window = failed_start(move || open_core(&path, None));
    assert_eq!(screen(&window), "Rove cannot start");
    let buttons = with_role(&window, AccessibleRole::Button);
    assert_eq!(labels(&buttons), ["Close Rove"]);
    let reason = buttons[0].accessible_description().unwrap();
    assert!(reason.contains("damaged"), "{reason}");
    assert!(with_role(&window, AccessibleRole::ListItem).is_empty());
}

#[test]
fn a_newer_library_is_refused_and_left_alone() {
    let folder = Rc::new(tempfile::tempdir().unwrap());
    let running = open_in(&folder);
    drop(running);
    // The header field `user_version`, big-endian at offset 60, holds the schema version.
    let file = folder.path().join("rove.db");
    let mut bytes = std::fs::read(&file).unwrap();
    bytes[60..64].copy_from_slice(&9999_u32.to_be_bytes());
    std::fs::write(&file, &bytes).unwrap();

    let path = folder.path().to_owned();
    assert_eq!(open_core(&path, None).err(), Some(StartError::Newer));
    assert_eq!(std::fs::read(&file).unwrap(), bytes);
    let window = failed_start(|| Err(StartError::Newer));
    let button = &with_role(&window, AccessibleRole::Button)[0];
    let reason = button.accessible_description().unwrap();
    assert!(reason.contains("newer version of Rove"), "{reason}");
}

#[test]
fn a_second_rove_on_the_same_data_is_refused() {
    let first = open();
    let path = first.folder.path().to_owned();
    assert_eq!(open_core(&path, None).err(), Some(StartError::AlreadyOpen));
    drop(first);
}

#[test]
fn settings_say_when_logins_are_not_kept_and_why() {
    let folder = Rc::new(tempfile::tempdir().unwrap());
    let path = folder.path().to_owned();
    init_backend();
    for (reason, words) in [
        (
            SecretStoreError::Unavailable("canary".into()),
            "no password store",
        ),
        (SecretStoreError::Denied("canary".into()), "locked"),
    ] {
        let core = open_core(&path, Some(reason)).unwrap();
        let window = MainWindow::new().unwrap();
        let screens = connect(&window, Startup::with(move || Ok(core)), |_| {});
        assert_eq!(window.global::<App>().get_stage(), Stage::Ready);
        window.global::<Sections>().set_current(Section::Settings);
        window.show().unwrap();
        settle();
        let texts = labels(&with_role(&window, AccessibleRole::Text));
        let text = texts
            .iter()
            .find(|text| text.contains("forget your logins"));
        let text = text.expect("the setting is explained");
        assert!(text.contains(words) && !text.contains("canary"), "{text}");
        screens.close();
    }
}
