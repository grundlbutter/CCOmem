//! The memory of a running game client, for the code that knows what it means.

use ccomem_core::source::{Cost, Source};
use ccomem_win_read::{GameProcess, WinError};
use std::cell::Cell;

/// A running game client as a [`Source`]: each read is one read of its memory, all of the
/// range or nothing. It counts what it is asked for.
#[derive(Debug)]
pub struct ProcessSource<'a> {
    process: &'a GameProcess,
    image_base: u64,
    cost: Cell<Cost>,
}

impl<'a> ProcessSource<'a> {
    /// Asks Windows where the program image lies. A process that is only just starting has
    /// none yet: that is an error value, and it can be asked again later.
    pub fn new(process: &'a GameProcess) -> Result<ProcessSource<'a>, WinError> {
        let (image_base, _) = process.main_module()?;
        Ok(ProcessSource {
            process,
            image_base,
            cost: Cell::default(),
        })
    }

    /// How many reads and how many bytes it was asked for so far.
    pub fn cost(&self) -> Cost {
        self.cost.get()
    }
}

impl Source for ProcessSource<'_> {
    fn read(&self, addr: u64, len: usize) -> Option<Vec<u8>> {
        let asked = Cost {
            reads: 1,
            bytes: len,
        };
        self.cost.set(self.cost.get().plus(asked));
        self.process.read(addr, len).ok()
    }

    fn image_base(&self) -> u64 {
        self.image_base
    }
}
