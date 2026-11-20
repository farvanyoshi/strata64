//! Sparse, copy-on-write storage for fabric bytes.
//!
//! Backends own addressing, ordering, transactions and publication. This
//! container keeps boundary trials and checkpoints from copying every page
//! reference when a single DMA chunk changes one page.

use super::execution::AddressSpace;
use std::{collections::BTreeMap, sync::Arc};

pub(super) const PAGE: usize = 4096;
const PAGES_PER_GROUP: u64 = 64;
const MAX_PAGES: usize = 64 * 1024 * 1024 / PAGE;

type Page = Arc<[u8; PAGE]>;
type Group = Arc<BTreeMap<u8, Page>>;

#[derive(Clone, Default)]
pub(super) struct FabricPages {
    groups: BTreeMap<(AddressSpace, u64), Group>,
    pages: usize,
}

impl FabricPages {
    pub fn get(&self, space: AddressSpace, page: u64) -> Option<&[u8; PAGE]> {
        let group = self.groups.get(&(space, page / PAGES_PER_GROUP))?;
        group
            .get(&((page % PAGES_PER_GROUP) as u8))
            .map(Arc::as_ref)
    }

    pub fn write_page(&mut self, space: AddressSpace, page: u64) -> Option<&mut [u8; PAGE]> {
        use std::collections::btree_map::Entry;
        if self.pages == MAX_PAGES && self.get(space, page).is_none() {
            return None;
        }
        let group = Arc::make_mut(
            self.groups
                .entry((space, page / PAGES_PER_GROUP))
                .or_default(),
        );
        let entry = match group.entry((page % PAGES_PER_GROUP) as u8) {
            Entry::Occupied(entry) => entry.into_mut(),
            Entry::Vacant(entry) => {
                self.pages += 1;
                entry.insert(Arc::new([0; PAGE]))
            }
        };
        Some(Arc::make_mut(entry))
    }

    pub fn iter(&self) -> impl Iterator<Item = (AddressSpace, u64, &[u8; PAGE])> {
        self.groups.iter().flat_map(|(&(space, group), pages)| {
            pages.iter().map(move |(&index, page)| {
                (
                    space,
                    group * PAGES_PER_GROUP + u64::from(index),
                    page.as_ref(),
                )
            })
        })
    }
}
