//! Links a program writes with OSC 8. A cell holds a link's number, and this holds its address.
//!
//! Follows `common/services/OscLinkService.ts` of xterm.js. xterm follows each link's rows to know when
//! to forget it. Here the addresses no cell uses any more are dropped now and then instead.
//! Copyright (c) 2022 The xterm.js authors. MIT License.

use std::collections::{HashMap, HashSet};

const FIRST_SWEEP: usize = 256;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Link {
    /// The name a program gives the parts of one link, so they light up together.
    pub id: Option<String>,
    pub uri: String,
}

#[derive(Debug)]
pub(super) struct Links {
    next: u32,
    by_number: HashMap<u32, Link>,
    named: HashMap<Link, u32>,
    sweep_at: usize,
}

impl Links {
    pub(super) fn new() -> Self {
        Self {
            next: 1,
            by_number: HashMap::new(),
            named: HashMap::new(),
            sweep_at: FIRST_SWEEP,
        }
    }

    pub(super) fn get(&self, number: u32) -> Option<&Link> {
        self.by_number.get(&number)
    }

    pub(super) fn add(&mut self, link: Link) -> u32 {
        if link.id.is_some() {
            if let Some(number) = self.named.get(&link) {
                return *number;
            }
            self.named.insert(link.clone(), self.next);
        }
        let number = self.next;
        self.by_number.insert(number, link);
        self.next += 1;
        number
    }

    pub(super) fn needs_sweep(&self) -> bool {
        self.by_number.len() >= self.sweep_at
    }

    pub(super) fn keep_only(&mut self, used: &HashSet<u32>) {
        self.by_number.retain(|number, _| used.contains(number));
        self.named.retain(|_, number| used.contains(number));
        self.sweep_at = (self.by_number.len() * 2).max(FIRST_SWEEP);
    }
}
