//! Covers for the rows on screen: which are in memory, and which to fetch next.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::{Rc, Weak};
use std::time::{Duration, Instant};

use rove_types::ArtworkRef;
use slint::Image;

use super::Spawn;
use crate::core::Core;

/// The side of a cover, in pixels. Twice the largest size on screen, for dense displays.
pub const SIDE: u32 = 128;
/// As many as the core fetches at once.
const TOGETHER: usize = 2;
/// Older wishes are dropped: after a fast scroll nobody looks at the rows that flew by.
const WISHES: usize = 40;
/// Some screens full. Each takes 64 KB.
const KEPT: usize = 400;
const TRY_AGAIN: Duration = Duration::from_secs(60);

enum Cover {
    Here(Image),
    /// Since when it is known to be missing.
    Missing(Instant),
}

pub struct Covers {
    core: Rc<Core>,
    spawn: Spawn,
    held: RefCell<HashMap<ArtworkRef, (Cover, u64)>>,
    /// The most urgent is last.
    wanted: RefCell<Vec<ArtworkRef>>,
    fetching: RefCell<Vec<ArtworkRef>>,
    /// Counts the looks, to know which cover was not looked at for longest.
    looks: Cell<u64>,
    arrived: RefCell<Vec<Box<dyn Fn()>>>,
    me: Weak<Self>,
}

impl Covers {
    pub fn new(core: &Rc<Core>, spawn: Spawn) -> Rc<Self> {
        Rc::new_cyclic(|me| Self {
            core: Rc::clone(core),
            spawn,
            held: RefCell::default(),
            wanted: RefCell::default(),
            fetching: RefCell::default(),
            looks: Cell::new(0),
            arrived: RefCell::default(),
            me: me.clone(),
        })
    }

    /// `arrived` is called after each new cover. Then ask again for what is on screen.
    pub fn on_arrived(&self, arrived: impl Fn() + 'static) {
        self.arrived.borrow_mut().push(Box::new(arrived));
    }

    /// The cover, or an empty image until it is here.
    pub fn get(&self, artwork: Option<&ArtworkRef>) -> Image {
        let Some(artwork) = artwork else {
            return Image::default();
        };
        self.looks.set(self.looks.get() + 1);
        if let Some((cover, looked)) = self.held.borrow_mut().get_mut(artwork) {
            *looked = self.looks.get();
            match cover {
                Cover::Here(image) => return image.clone(),
                Cover::Missing(since) if since.elapsed() < TRY_AGAIN => return Image::default(),
                Cover::Missing(_) => {}
            }
        }
        if !self.fetching.borrow().contains(artwork) {
            let mut wanted = self.wanted.borrow_mut();
            wanted.retain(|other| other != artwork);
            wanted.push(artwork.clone());
            if wanted.len() > WISHES {
                wanted.remove(0);
            }
        }
        self.fetch_next();
        Image::default()
    }

    fn fetch_next(&self) {
        while self.fetching.borrow().len() < TOGETHER {
            let Some(next) = self.wanted.borrow_mut().pop() else {
                return;
            };
            self.fetching.borrow_mut().push(next.clone());
            let cover = self.core.cover(next.clone(), SIDE);
            let me = self.me.clone();
            (self.spawn)(Box::pin(async move {
                let cover = match cover.await {
                    Ok(pixels) => Cover::Here(Image::from_rgba8(pixels)),
                    Err(error) => {
                        tracing::debug!(%error, "a cover is missing");
                        Cover::Missing(Instant::now())
                    }
                };
                if let Some(me) = me.upgrade() {
                    me.keep(next, cover);
                }
            }));
        }
    }

    fn keep(&self, artwork: ArtworkRef, cover: Cover) {
        self.fetching.borrow_mut().retain(|other| *other != artwork);
        let here = matches!(cover, Cover::Here(_));
        {
            let mut held = self.held.borrow_mut();
            held.insert(artwork, (cover, self.looks.get()));
            if held.len() > KEPT {
                let oldest = held.iter().min_by_key(|(_, (_, looked))| *looked);
                if let Some(oldest) = oldest.map(|(artwork, _)| artwork.clone()) {
                    held.remove(&oldest);
                }
            }
        }
        if here {
            for arrived in &*self.arrived.borrow() {
                arrived();
            }
        }
        self.fetch_next();
    }
}
