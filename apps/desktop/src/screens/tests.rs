//! Drives the real window through its accessibility tree and with key events, without a display.

mod home;
mod library;
mod playback;
mod servers;
mod start;
#[path = "../../../../crates/app/tests/common/server.rs"]
mod subsonic;

use i_slint_backend_testing::{AccessibleRole, ElementHandle, ElementQuery, init_no_event_loop};
use slint::platform::{Key, WindowEvent};
use slint::{ComponentHandle as _, Model as _, SharedString};

use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use rove_app::{
    DeviceInfo, Granted, OutputBackend, OutputError, OutputStream, PcmFormat, Platform, Render,
    SampleKind, SystemClock,
};
use rove_platform::{Paths, SecretStoreError, SessionOnlySecrets};
use rove_types::config::Accent;

use super::appearance::ACCENTS;
use super::{Screens, State, Task, connect};
use crate::core::{Core, Devices, StartError, Startup};
use crate::ui::{App, Appearance, MainWindow, Section, Sections, Stage, ThemeChoice, Tokens};

struct Folder(PathBuf);

impl Paths for Folder {
    fn data(&self) -> &Path {
        &self.0
    }
    fn cache(&self) -> &Path {
        &self.0
    }
    fn downloads(&self) -> &Path {
        &self.0
    }
    fn logs(&self) -> &Path {
        &self.0
    }
}

/// A thread can have the test backend once only.
fn init_backend() {
    thread_local!(static READY: Cell<bool> = const { Cell::new(false) });
    if !READY.replace(true) {
        init_no_event_loop();
    }
}

thread_local! {
    static TASKS: RefCell<Vec<Task>> = RefCell::default();
}

/// A device that plays when the test pulls.
#[derive(Clone, Default)]
struct Speaker(Arc<Mutex<Option<Box<dyn Render>>>>);

struct Stream;

impl OutputBackend for Speaker {
    fn preferred_rate(&self) -> Option<u32> {
        None
    }

    fn open(
        &mut self,
        _want: PcmFormat,
        render: Box<dyn Render>,
    ) -> Result<Box<dyn OutputStream>, OutputError> {
        *self.0.lock().unwrap() = Some(render);
        Ok(Box::new(Stream))
    }
}

impl OutputStream for Stream {
    fn set_running(&mut self, _running: bool) -> Result<(), OutputError> {
        Ok(())
    }

    fn lost(&self) -> bool {
        false
    }

    fn granted(&self) -> Option<Granted> {
        Some(Granted {
            name: "Test speaker".to_owned(),
            sample: SampleKind::Int32,
            spread: false,
        })
    }
}

thread_local! {
    /// What the folder dialog of this test answers.
    static PICKED: RefCell<Option<PathBuf>> = RefCell::default();
}

fn open_core(folder: &Path, reason: Option<SecretStoreError>) -> Result<Core, StartError> {
    open_core_with(folder, reason, Speaker::default())
}

fn open_core_with(
    folder: &Path,
    reason: Option<SecretStoreError>,
    speaker: Speaker,
) -> Result<Core, StartError> {
    let platform = Platform {
        paths: Arc::new(Folder(folder.to_owned())),
        secrets: Arc::new(SessionOnlySecrets::new()),
        secret_fallback: reason,
        clock: Arc::new(SystemClock::default()),
    };
    let devices = Devices {
        output: Box::new(speaker),
        pick_folder: || Box::pin(std::future::ready(PICKED.with_borrow(Clone::clone))),
        list_devices: || {
            vec![DeviceInfo {
                id: "test:headphones".to_owned(),
                name: "Headphones".to_owned(),
            }]
        },
    };
    Core::open_with(platform, devices)
}

/// The program on the library in a folder. Its tasks run in [`settle`].
struct Running {
    window: MainWindow,
    screens: Rc<Screens>,
    folder: Rc<tempfile::TempDir>,
    speaker: Speaker,
}

impl std::ops::Deref for Running {
    type Target = MainWindow;
    fn deref(&self) -> &MainWindow {
        &self.window
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        self.screens.close();
    }
}

impl Running {
    fn core(&self) -> Rc<Core> {
        match &*self.screens.state.borrow() {
            State::Ready { core, .. } => Rc::clone(core),
            _ => panic!("the library is not open"),
        }
    }
}

fn open_in(folder: &Rc<tempfile::TempDir>) -> Running {
    init_backend();
    let window = MainWindow::new().unwrap();
    let path = folder.path().to_owned();
    let speaker = Speaker::default();
    let device = speaker.clone();
    let startup = Startup::with(move || open_core_with(&path, None, device));
    let spawn = |task| TASKS.with_borrow_mut(|tasks| tasks.push(task));
    let screens = connect(&window, startup, spawn);
    // On a busy machine opening can take longer than the program waits.
    while matches!(&*screens.state.borrow(), State::Opening { .. }) {
        std::thread::sleep(Duration::from_millis(5));
        screens.poll();
    }
    window.show().unwrap();
    settle();
    Running {
        window,
        screens,
        folder: Rc::clone(folder),
        speaker,
    }
}

fn open() -> Running {
    open_in(&Rc::new(tempfile::tempdir().unwrap()))
}

/// Runs the tasks of the interface, and those that they start, to their end.
fn settle() {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap();
    loop {
        // Lets change handlers and new elements settle.
        i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(1));
        let tasks = TASKS.take();
        if tasks.is_empty() {
            return;
        }
        for task in tasks {
            runtime.block_on(task);
        }
    }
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
    settle();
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
        settle();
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
    // Tall enough for all of them, because what is outside of the window is not found.
    window
        .window()
        .set_size(slint::LogicalSize::new(1000.0, 2000.0));
    window.global::<Sections>().set_current(Section::Settings);
    let tokens = window.global::<Tokens>();
    let accents: Vec<_> = tokens.get_accents().iter().collect();
    let choices = with_role(&window, AccessibleRole::RadioButton);
    // The three themes come first, then the accents, the two sound devices of the tests and the two ways
    // to change the sample rate.
    assert_eq!(choices.len(), 3 + accents.len() + 2 + 2);
    let stored: Vec<_> = ACCENTS.iter().map(|accent| format!("{accent:?}")).collect();
    let shown: Vec<_> = accents.iter().map(|accent| format!("{accent:?}")).collect();
    assert_eq!(stored, shown);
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
    ElementHandle::find_by_accessible_label(&window.window, "About")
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
        settle();
        for role in [
            AccessibleRole::Button,
            AccessibleRole::ListItem,
            AccessibleRole::RadioButton,
            AccessibleRole::Switch,
        ] {
            for element in with_role(&window, role) {
                assert!(!element.accessible_label().unwrap_or_default().is_empty());
            }
        }
    }
}

/// Text inside a control must not appear a second time, next to the control's own name.
#[test]
fn a_control_is_one_element_for_a_screen_reader() {
    let window = open();
    let named = ElementHandle::find_by_accessible_label(&window.window, "Songs");
    assert_eq!(named.count(), 1);
}
