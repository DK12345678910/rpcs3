//! Transposition table: a big hash table of positions already searched,
//! so the engine does not repeat work when the same position is reached
//! by a different move order.

use crate::types::Move;

pub const BOUND_EXACT: u8 = 1;
/// The real score is at least this (the search failed high).
pub const BOUND_LOWER: u8 = 2;
/// The real score is at most this (the search failed low).
pub const BOUND_UPPER: u8 = 3;

#[derive(Clone, Copy, Default)]
pub struct Entry {
    pub key: u64,
    pub mv: Move,
    pub score: i16,
    pub depth: i8,
    pub bound: u8,
    pub age: u8,
}

pub struct TranspositionTable {
    entries: Vec<Entry>,
    age: u8,
}

impl TranspositionTable {
    pub fn new(mb: usize) -> TranspositionTable {
        let count = (mb.max(1) * 1024 * 1024 / std::mem::size_of::<Entry>()).max(1);
        TranspositionTable {
            entries: vec![Entry::default(); count],
            age: 0,
        }
    }

    pub fn resize(&mut self, mb: usize) {
        *self = TranspositionTable::new(mb);
    }

    pub fn clear(&mut self) {
        self.entries.iter_mut().for_each(|e| *e = Entry::default());
        self.age = 0;
    }

    pub fn new_search(&mut self) {
        self.age = self.age.wrapping_add(1);
    }

    #[inline(always)]
    fn index(&self, key: u64) -> usize {
        // Maps the key evenly onto the table without needing a power-of-two size.
        ((key as u128 * self.entries.len() as u128) >> 64) as usize
    }

    #[inline]
    pub fn probe(&self, key: u64) -> Option<Entry> {
        let e = self.entries[self.index(key)];
        if e.bound != 0 && e.key == key {
            Some(e)
        } else {
            None
        }
    }

    #[inline]
    pub fn store(&mut self, key: u64, mv: Move, score: i32, depth: i32, bound: u8) {
        let age = self.age;
        let i = self.index(key);
        let e = &mut self.entries[i];
        let replace = e.key != key || e.age != age || bound == BOUND_EXACT || depth >= e.depth as i32 - 2;
        if replace {
            let mv = if mv.is_null() && e.key == key { e.mv } else { mv };
            *e = Entry {
                key,
                mv,
                score: score as i16,
                depth: depth.clamp(-128, 127) as i8,
                bound,
                age,
            };
        }
    }

    /// How full the table is, in parts per thousand (for the GUI).
    pub fn hashfull(&self) -> usize {
        let sample = self.entries.len().min(1000);
        let used = self.entries[..sample]
            .iter()
            .filter(|e| e.bound != 0 && e.age == self.age)
            .count();
        used * 1000 / sample.max(1)
    }
}
