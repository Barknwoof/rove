//! Fills the screens from the core. Layout, wording and navigation live in `ui/`.

mod appearance;
mod covers;
mod home;
mod library;
mod lyrics;
mod pages;
mod picker;
mod player;
mod rows;
mod search;
mod servers;
#[cfg(test)]
mod tests;

use std::cell::RefCell;
use std::future::Future;
use std::pin::Pin;
use std::rc::Rc;
use std::time::Duration;

use rove_app::{Event, SecretState};
use rove_platform::Persistence;
use rove_types::SecretErrorKind;
use slint::{ComponentHandle as _, Timer, TimerMode, Weak};

use crate::core::{Core, StartError, Startup};
use crate::ui::{App, AppInfo, Catalogue, LoginStorage, MainWindow, Problem, Stage};
use covers::Covers;
use home::HomeShelves;
use library::Library;
use picker::PlaylistPicker;
use search::Search;
use servers::ServerList;

/// Until then the window is not shown, so that it appears once, in the right theme and with its content.
const PATIENCE: Duration = Duration::from_millis(400);
const POLL: Duration = Duration::from_millis(50);

type Task = Pin<Box<dyn Future<Output = ()>>>;
/// Runs a task on the interface thread. Tests decide themselves when that happens.
type Spawn = fn(Task);

pub fn on_the_event_loop(task: Task) {
    if let Err(error) = slint::spawn_local(task) {
        tracing::error!(%error, "a task of the interface could not start");
    }
}

/// The program behind the window.
pub struct Screens {
    window: Weak<MainWindow>,
    spawn: Spawn,
    state: RefCell<State>,
}

enum State {
    Opening {
        startup: Startup,
        _poll: Timer,
    },
    Ready {
        core: Rc<Core>,
        _home: Rc<HomeShelves>,
        _library: Rc<Library>,
        _search: Rc<Search>,
        _picker: Rc<PlaylistPicker>,
        _servers: Rc<ServerList>,
        _player: Timer,
    },
    Failed,
}

/// Shows the library as soon as it is open. This waits a moment for it, so call it before the window is visible.
pub fn connect(window: &MainWindow, startup: Startup, spawn: Spawn) -> Rc<Screens> {
    window
        .global::<AppInfo>()
        .set_version(Core::version().into());
    window.global::<App>().on_quit(|| {
        // It fails only if the loop has ended already.
        let _ = slint::quit_event_loop();
    });
    let opened = startup.wait(PATIENCE);
    let screens = Rc::new(Screens {
        window: window.as_weak(),
        spawn,
        state: RefCell::new(State::Failed),
    });
    match opened {
        Some(result) => screens.opened(result),
        None => {
            let poll = Timer::default();
            let weak = Rc::downgrade(&screens);
            poll.start(TimerMode::Repeated, POLL, move || {
                if let Some(screens) = weak.upgrade() {
                    screens.poll();
                }
            });
            screens.state.replace(State::Opening {
                startup,
                _poll: poll,
            });
        }
    }
    screens
}

impl Screens {
    fn poll(&self) {
        let result = match &*self.state.borrow() {
            State::Opening { startup, .. } => startup.wait(Duration::ZERO),
            _ => None,
        };
        if let Some(result) = result {
            self.opened(result);
        }
    }

    fn opened(&self, result: Result<Core, StartError>) {
        let Some(window) = self.window.upgrade() else {
            return;
        };
        let app = window.global::<App>();
        let core = match result {
            Ok(core) => Rc::new(core),
            Err(error) => {
                self.state.replace(State::Failed);
                app.set_problem(error.into());
                app.set_stage(Stage::Failed);
                return;
            }
        };
        app.set_login_storage(core.secret_state().into());
        appearance::connect(&window, &core, self.spawn);
        let covers = Covers::new(&core, self.spawn);
        let library = Library::connect(&window, &core, &covers, self.spawn);
        let weak = self.window.clone();
        core.listen(move |event| {
            if matches!(event, Event::Library(_) | Event::SourcesChanged) {
                // Fails while the program ends, when nobody looks any more.
                let _ = weak.upgrade_in_event_loop(|window| {
                    window.global::<Catalogue>().invoke_changed();
                });
            }
        });
        library.refresh();
        let servers = ServerList::connect(&window, &core, self.spawn);
        let player = player::connect(&window, &core, &covers, self.spawn);
        self.state.replace(State::Ready {
            core: Rc::clone(&core),
            _search: Search::connect(&window, &core, &covers, &library, self.spawn),
            _home: HomeShelves::connect(&window, &core, &covers, &library, self.spawn),
            _library: library,
            _picker: PlaylistPicker::connect(&window, &core, &covers, self.spawn),
            _servers: servers,
            _player: player,
        });
        app.set_stage(Stage::Ready);
    }

    /// Stores and closes everything. Blocks for a few seconds at most.
    pub fn close(&self) {
        match self.state.replace(State::Failed) {
            State::Ready { core, .. } => core.close(),
            State::Opening { startup, .. } => startup.abandon(),
            State::Failed => {}
        }
    }
}

impl From<StartError> for Problem {
    fn from(error: StartError) -> Self {
        match error {
            StartError::AlreadyOpen => Self::AlreadyOpen,
            StartError::Newer => Self::Newer,
            StartError::Damaged => Self::Damaged,
            StartError::DiskFull => Self::DiskFull,
            StartError::NoAccess => Self::NoAccess,
            StartError::Other => Self::Other,
        }
    }
}

impl From<SecretState> for LoginStorage {
    fn from(state: SecretState) -> Self {
        match (state.persistence, state.fallback) {
            (Persistence::Persistent, _) => Self::Kept,
            (Persistence::SessionOnly, Some(SecretErrorKind::Denied)) => Self::SessionDenied,
            (Persistence::SessionOnly, Some(SecretErrorKind::Corrupt)) => Self::SessionDamaged,
            (Persistence::SessionOnly, Some(SecretErrorKind::Unavailable) | None) => {
                Self::SessionNoStore
            }
            (Persistence::SessionOnly, Some(SecretErrorKind::Failed)) => Self::SessionFailed,
        }
    }
}
