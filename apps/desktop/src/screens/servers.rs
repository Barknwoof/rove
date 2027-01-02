//! The music servers: adding, reading and removing them.

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

use rove_app::{NewServer, OpId, ServerInfo, Wanted};
use rove_types::{ErrorKind, RoveError, Secret, SourceId};
use slint::{ComponentHandle as _, Model as _, ModelRc, VecModel};

use super::Spawn;
use crate::core::Core;
use crate::ui::{MainWindow, ServerData, ServerState, ServerTrouble, Servers};

pub struct ServerList {
    window: slint::Weak<MainWindow>,
    core: Rc<Core>,
    spawn: Spawn,
    rows: Rc<VecModel<ServerData>>,
    /// The source of each row, and the operation that is reading it.
    sources: RefCell<Vec<(SourceId, Option<OpId>)>>,
    adding: Cell<bool>,
    me: Weak<Self>,
}

impl ServerList {
    /// Shows the servers and reads what is new on each.
    pub fn connect(window: &MainWindow, core: &Rc<Core>, spawn: Spawn) -> Rc<Self> {
        let list = Rc::new_cyclic(|me| Self {
            window: window.as_weak(),
            core: Rc::clone(core),
            spawn,
            rows: Rc::default(),
            sources: RefCell::default(),
            adding: Cell::new(false),
            me: me.clone(),
        });
        let servers = window.global::<Servers>();
        servers.set_servers(ModelRc::from(Rc::clone(&list.rows)));
        let me = list.me.clone();
        servers.on_add(move || {
            if let Some(list) = me.upgrade() {
                list.add();
            }
        });
        let me = list.me.clone();
        servers.on_read(move |row| {
            if let (Some(list), Ok(row)) = (me.upgrade(), usize::try_from(row)) {
                // Who asks for it has a reason to doubt what Rove has.
                list.read(row, Wanted::Everything);
            }
        });
        let me = list.me.clone();
        servers.on_remove(move |row| {
            if let (Some(list), Ok(row)) = (me.upgrade(), usize::try_from(row)) {
                list.remove(row);
            }
        });

        let known = core.servers();
        let me = list.me.clone();
        spawn(Box::pin(async move {
            let known = known.await;
            let Some(list) = me.upgrade() else {
                return;
            };
            match known {
                Ok(known) => {
                    for server in known {
                        let row = list.show(server);
                        list.read(row, Wanted::News);
                    }
                }
                Err(error) => tracing::error!(%error, "the servers could not be listed"),
            }
        }));
        list
    }

    /// Adds a row, unless the server has one already, and returns which it is.
    fn show(&self, server: ServerInfo) -> usize {
        let mut sources = self.sources.borrow_mut();
        if let Some(row) = sources.iter().position(|(id, _)| *id == server.id) {
            return row;
        }
        sources.push((server.id, None));
        self.rows.push(ServerData {
            name: server.name.into(),
            address: server.url.into(),
            state: ServerState::Ready,
            trouble: ServerTrouble::None,
        });
        sources.len() - 1
    }

    fn set_state(&self, row: usize, state: ServerState, trouble: ServerTrouble) {
        if let Some(mut data) = self.rows.row_data(row) {
            data.state = state;
            data.trouble = trouble;
            self.rows.set_row_data(row, data);
        }
    }

    fn add(&self) {
        let Some(window) = self.window.upgrade() else {
            return;
        };
        if self.adding.replace(true) {
            return;
        }
        let servers = window.global::<Servers>();
        servers.set_adding(true);
        servers.set_trouble(ServerTrouble::None);
        let added = self.core.add_server(NewServer {
            name: String::new(),
            url: servers.get_address().into(),
            user: servers.get_user().into(),
            password: Secret::new(servers.get_password().into()),
        });
        let me = self.me.clone();
        (self.spawn)(Box::pin(async move {
            let added = added.await;
            let Some(list) = me.upgrade() else {
                return;
            };
            list.adding.set(false);
            if let Some(window) = list.window.upgrade() {
                let servers = window.global::<Servers>();
                servers.set_adding(false);
                match &added {
                    Ok(_) => {
                        servers.set_address("".into());
                        servers.set_user("".into());
                        servers.set_password("".into());
                    }
                    Err(error) => servers.set_trouble(trouble(error)),
                }
            }
            match added {
                Ok(server) => {
                    let row = list.show(server);
                    list.read(row, Wanted::News);
                }
                Err(error) => tracing::warn!(%error, "a server was not added"),
            }
        }));
    }

    fn read(&self, row: usize, wanted: Wanted) {
        let (id, op) = match self.sources.borrow_mut().get_mut(row) {
            Some((id, op @ None)) => (id.clone(), *op.insert(self.core.new_operation())),
            _ => return,
        };
        self.set_state(row, ServerState::Reading, ServerTrouble::None);
        let read = self.core.sync_source(op, id.clone(), wanted);
        let me = self.me.clone();
        (self.spawn)(Box::pin(async move {
            let read = read.await;
            let Some(list) = me.upgrade() else {
                return;
            };
            // Another row may have gone meanwhile, or this one.
            let row = {
                let mut sources = list.sources.borrow_mut();
                let Some(row) = sources.iter().position(|(other, _)| *other == id) else {
                    return;
                };
                sources[row].1 = None;
                row
            };
            match read {
                Ok(_) => list.set_state(row, ServerState::Ready, ServerTrouble::None),
                Err(error) => list.set_state(row, ServerState::Failed, trouble(&error)),
            }
        }));
    }

    fn remove(&self, row: usize) {
        if row >= self.sources.borrow().len() {
            return;
        }
        let (id, op) = self.sources.borrow_mut().remove(row);
        self.rows.remove(row);
        if let Some(op) = op {
            self.core.cancel(op);
        }
        let removed = self.core.remove_source(id);
        (self.spawn)(Box::pin(async move {
            if let Err(error) = removed.await {
                // It is back after the next start.
                tracing::error!(%error, "a server could not be removed");
            }
        }));
    }
}

fn trouble(error: &RoveError) -> ServerTrouble {
    match error {
        RoveError::InvalidInput { what: "user name" } => ServerTrouble::User,
        RoveError::InvalidInput { .. } => ServerTrouble::Address,
        RoveError::NotFound { what: "login" } => ServerTrouble::LoginLost,
        RoveError::Secrets { .. } => ServerTrouble::LoginStore,
        RoveError::Source { kind, .. } => match kind {
            ErrorKind::Offline
            | ErrorKind::Timeout
            | ErrorKind::ServerFault
            | ErrorKind::RateLimited => ServerTrouble::Away,
            ErrorKind::Tls => ServerTrouble::Insecure,
            ErrorKind::AuthRejected | ErrorKind::NotPermitted => ServerTrouble::Login,
            ErrorKind::AuthLockedOut => ServerTrouble::Locked,
            ErrorKind::NotFound | ErrorKind::BadResponse | ErrorKind::Unsupported => {
                ServerTrouble::NotAServer
            }
            ErrorKind::Cancelled => ServerTrouble::Other,
        },
        _ => ServerTrouble::Other,
    }
}
