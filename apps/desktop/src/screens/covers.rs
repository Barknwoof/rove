//! Covers for the rows on screen: which are in memory, and which to fetch next.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::{Rc, Weak};
use std::time::{Duration, Instant};

use rove_types::ArtworkRef;
use slint::Image;

use super::Spawn;
use crate::core::Core;

/// How large a cover is wanted. Each has about twice the pixels of its place on screen, for dense displays.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Size {
    /// In a list and in the player bar.
    Row,
    /// Above the text of a tile.
    Tile,
}

impl Size {
    /// The longer side, in pixels.
    const fn side(self) -> u32 {
        match self {
            Self::Row => 128,
            Self::Tile => 384,
        }
    }
}

type Key = (ArtworkRef, Size);
/// As many as the core fetches at once.
const TOGETHER: usize = 2;
/// Older wishes are dropped: after a fast scroll nobody looks at the rows that flew by.
const WISHES: usize = 40;
/// Some screens full: about 1,000 rows or 110 tiles.
const KEPT_BYTES: usize = 64 * 1024 * 1024;
const TRY_AGAIN: Duration = Duration::from_secs(60);

enum Cover {
    Here(Image),
    /// Since when it is known to be missing.
    Missing(Instant),
}

impl Cover {
    /// About what it takes in memory.
    fn bytes(&self) -> usize {
        match self {
            Self::Here(image) => {
                let size = image.size();
                size.width as usize * size.height as usize * 4
            }
            Self::Missing(_) => 256,
        }
    }
}

pub struct Covers {
    core: Rc<Core>,
    spawn: Spawn,
    held: RefCell<HashMap<Key, (Cover, u64)>>,
    /// The most urgent is last.
    wanted: RefCell<Vec<Key>>,
    fetching: RefCell<Vec<Key>>,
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
    pub fn get(&self, artwork: Option<&ArtworkRef>, size: Size) -> Image {
        let Some(artwork) = artwork else {
            return Image::default();
        };
        let key = (artwork.clone(), size);
        self.looks.set(self.looks.get() + 1);
        if let Some((cover, looked)) = self.held.borrow_mut().get_mut(&key) {
            *looked = self.looks.get();
            match cover {
                Cover::Here(image) => return image.clone(),
                Cover::Missing(since) if since.elapsed() < TRY_AGAIN => return Image::default(),
                Cover::Missing(_) => {}
            }
        }
        if !self.fetching.borrow().contains(&key) {
            let mut wanted = self.wanted.borrow_mut();
            wanted.retain(|other| *other != key);
            wanted.push(key);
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
            let cover = self.core.cover(next.0.clone(), next.1.side());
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

    fn keep(&self, key: Key, cover: Cover) {
        self.fetching.borrow_mut().retain(|other| *other != key);
        let here = matches!(cover, Cover::Here(_));
        {
            let mut held = self.held.borrow_mut();
            held.insert(key, (cover, self.looks.get()));
            let mut bytes: usize = held.values().map(|(cover, _)| cover.bytes()).sum();
            while bytes > KEPT_BYTES && held.len() > 1 {
                let oldest = held.iter().min_by_key(|(_, (_, looked))| *looked);
                let Some(oldest) = oldest.map(|(key, _)| key.clone()) else {
                    break;
                };
                bytes -= held.remove(&oldest).map_or(0, |(cover, _)| cover.bytes());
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
