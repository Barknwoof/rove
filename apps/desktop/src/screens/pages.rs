//! Which pages of a long list are in memory, and which to read next. No input or output happens here.

use std::collections::HashMap;

/// Rows per page, the most that the core gives at once.
pub const PAGE: u32 = rove_app::MAX_PAGE;
/// Pages kept. A window shows two at most; the others make scrolling back free.
const KEPT: usize = 12;
/// This close to the end of a page, the next one is read ahead.
const NEAR: u32 = 40;
/// Older wishes are dropped: after a fast drag nobody looks at the pages that flew by.
const WISHES: usize = 4;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Request {
    pub version: u64,
    pub offset: u32,
}

struct Page<T> {
    rows: Vec<T>,
    /// False once the list has changed. The rows are shown until newer ones arrive.
    fresh: bool,
}

struct Loading {
    page: u32,
    /// The list changed since the request, so the answer may be old already.
    outdated: bool,
}

pub struct Pages<T> {
    version: u64,
    total: u32,
    held: HashMap<u32, Page<T>>,
    /// The most urgent is last.
    wanted: Vec<u32>,
    /// One at a time, so that a newer wish never waits behind older ones.
    loading: Option<Loading>,
    last_read: u32,
}

impl<T: Clone> Pages<T> {
    pub fn new(version: u64, total: u32) -> Self {
        Self {
            version,
            total,
            held: HashMap::new(),
            wanted: Vec::new(),
            loading: None,
            last_read: 0,
        }
    }

    pub fn total(&self) -> u32 {
        self.total
    }

    /// The row if it is in memory. Notes what has to be read, for [`next`](Self::next).
    pub fn row(&mut self, index: u32) -> Option<T> {
        if index >= self.total {
            return None;
        }
        let (page, place) = (index / PAGE, index % PAGE);
        self.last_read = page;
        if place < NEAR && page > 0 {
            self.want(page - 1);
        }
        if place >= PAGE - NEAR && page < (self.total - 1) / PAGE {
            self.want(page + 1);
        }
        self.want(page);
        self.held.get(&page)?.rows.get(place as usize).cloned()
    }

    fn want(&mut self, page: u32) {
        let loading = self.loading.as_ref();
        if self.held.get(&page).is_some_and(|held| held.fresh)
            || loading.is_some_and(|loading| loading.page == page)
        {
            return;
        }
        self.wanted.retain(|other| *other != page);
        self.wanted.push(page);
        if self.wanted.len() > WISHES {
            self.wanted.remove(0);
        }
    }

    /// The next page to read, unless one is being read. Answer with one of the three calls below.
    pub fn next(&mut self) -> Option<Request> {
        if self.loading.is_some() {
            return None;
        }
        let page = self.wanted.pop()?;
        self.loading = Some(Loading {
            page,
            outdated: false,
        });
        Some(Request {
            version: self.version,
            offset: page * PAGE,
        })
    }

    /// The page arrived. Returns the index of its first row.
    pub fn loaded(&mut self, total: u32, rows: Vec<T>) -> u32 {
        let Some(loading) = self.loading.take() else {
            return 0;
        };
        self.total = total;
        let fresh = !loading.outdated;
        self.held.insert(loading.page, Page { rows, fresh });
        self.held.retain(|page, _| page * PAGE < total);
        self.wanted.retain(|page| page * PAGE < total);
        while self.held.len() > KEPT {
            let far = |page: &&u32| page.abs_diff(self.last_read);
            let Some(farthest) = self.held.keys().max_by_key(far).copied() else {
                break;
            };
            self.held.remove(&farthest);
        }
        loading.page * PAGE
    }

    /// The core said that the list has this version now. The same page is asked for again.
    pub fn stale(&mut self, version: u64) {
        self.version = version;
        let asked = self.loading.take();
        self.outdated();
        if let Some(asked) = asked {
            self.want(asked.page);
        }
    }

    pub fn failed(&mut self) {
        self.loading = None;
    }

    /// The list may have changed. Rows are read again when they are next looked at.
    pub fn outdated(&mut self) {
        for page in self.held.values_mut() {
            page.fresh = false;
        }
        if let Some(loading) = &mut self.loading {
            loading.outdated = true;
        }
    }

    /// First rows of the pages in memory.
    pub fn held(&self) -> Vec<u32> {
        self.held.keys().map(|page| page * PAGE).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rows(offset: u32, total: u32) -> Vec<u32> {
        (offset..total.min(offset + PAGE)).collect()
    }

    /// Reads until nothing is wanted.
    fn settle(pages: &mut Pages<u32>, total: u32) -> Vec<u32> {
        let mut read = Vec::new();
        while let Some(request) = pages.next() {
            read.push(request.offset / PAGE);
            pages.loaded(total, rows(request.offset, total));
        }
        read
    }

    #[test]
    fn rows_are_read_on_demand_and_ahead() {
        let mut pages = Pages::new(1, 1000);
        assert_eq!(pages.row(100), None);
        assert_eq!(settle(&mut pages, 1000), [0]);
        assert_eq!(pages.row(100), Some(100));
        assert_eq!(pages.next(), None, "nothing is read twice");

        assert_eq!(pages.row(PAGE - 1), Some(PAGE - 1));
        assert_eq!(settle(&mut pages, 1000), [1]);
        assert_eq!(pages.row(999), None);
        assert_eq!(
            settle(&mut pages, 1000),
            [4],
            "there is no page after the last"
        );
        assert_eq!(pages.row(999), Some(999));
        assert_eq!(pages.row(1000), None);
    }

    #[test]
    fn a_fast_drag_reads_where_it_ends_and_memory_stays_bounded() {
        let mut pages = Pages::new(1, 100_000);
        for page in 0..500 {
            pages.row(page * PAGE + 100);
        }
        assert_eq!(settle(&mut pages, 100_000), [499, 498, 497, 496]);
        for page in 0..500 {
            pages.row(page * PAGE + 100);
            settle(&mut pages, 100_000);
            assert!(pages.held().len() <= KEPT);
            assert!(
                pages.row(page * PAGE + 100).is_some(),
                "what is looked at stays"
            );
        }
    }

    #[test]
    fn a_changed_list_is_read_again_with_the_new_version() {
        let mut pages = Pages::new(1, 400);
        pages.row(100);
        settle(&mut pages, 400);
        pages.outdated();
        assert_eq!(
            pages.row(100),
            Some(100),
            "old rows stay until new ones come"
        );
        assert_eq!(pages.next().map(|request| request.version), Some(1));
        pages.stale(5);
        let again = pages.next();
        assert_eq!(
            again,
            Some(Request {
                version: 5,
                offset: 0
            })
        );
        assert_eq!(pages.loaded(50, rows(0, 50)), 0);
        assert_eq!(pages.total(), 50);
        assert_eq!(pages.row(100), None);
        assert_eq!(pages.next(), None);
    }

    #[test]
    fn a_change_during_a_read_makes_its_answer_old() {
        let mut pages = Pages::new(1, 200);
        pages.row(100);
        assert!(pages.next().is_some());
        pages.outdated();
        pages.loaded(200, rows(0, 200));
        assert_eq!(pages.row(100), Some(100));
        assert!(pages.next().is_some(), "it is read once more");
    }

    #[test]
    fn a_failure_is_not_repeated_until_someone_looks() {
        let mut pages = Pages::<u32>::new(1, 200);
        pages.row(100);
        assert!(pages.next().is_some());
        pages.failed();
        assert_eq!(pages.next(), None);
        pages.row(100);
        assert!(pages.next().is_some());
    }
}
