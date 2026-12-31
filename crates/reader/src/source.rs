//! The memory of a running game client, for the code that knows what it means.

use ccomem_core::mem::{MemError, Memory, Region, RegionFilter, Wiped};
use ccomem_core::source::{Cost, Source};
use ccomem_win_read::{GameProcess, ReadError, WinError};
use std::cell::Cell;
use std::ops::ControlFlow;

/// The most regions that a search is given. A process may have any number of them.
const MOST_REGIONS: usize = 65_536;

/// The most bytes that all of these regions have together: 4 GiB. The game uses less.
const MOST_BYTES: u64 = 4 << 30;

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

/// The memory of a running game client as a [`Memory`]. This is what the receive buffer is
/// looked for in.
pub struct ProcessMemory<'a> {
    process: &'a GameProcess,
    /// Whether to end. A search reads for a while, and nobody should wait for it.
    ends: &'a dyn Fn() -> bool,
}

impl<'a> ProcessMemory<'a> {
    /// The memory of this client. Once `ends` says yes, every read answers as if the client
    /// had ended.
    pub fn new(process: &'a GameProcess, ends: &'a dyn Fn() -> bool) -> ProcessMemory<'a> {
        ProcessMemory { process, ends }
    }
}

impl Memory for ProcessMemory<'_> {
    fn read(&self, addr: u64, len: usize) -> Result<Wiped, MemError> {
        if (self.ends)() {
            return Err(MemError::Gone);
        }
        let read = self.process.read(addr, len);
        read.map(Wiped::from).map_err(|error| match error {
            ReadError::Gone => MemError::Gone,
            ReadError::TooLarge => MemError::TooLarge,
            ReadError::Unreadable => MemError::Unreadable,
        })
    }

    fn regions(&self, want: RegionFilter) -> Result<Vec<Region>, MemError> {
        let mut regions = Vec::new();
        let (mut seen, mut bytes) = (0_usize, 0_u64);
        let walked = self.process.walk(|region| {
            seen += 1;
            if seen.is_multiple_of(1024) && (self.ends)() {
                return ControlFlow::Break(());
            }
            let found = Region {
                base: region.base,
                size: region.size,
                protect: region.protect,
                kind: region.kind,
            };
            if !region.in_use() || !want.passes(&found) {
                return ControlFlow::Continue(());
            }
            bytes = bytes.saturating_add(found.size);
            if bytes > MOST_BYTES || regions.len() == MOST_REGIONS {
                return ControlFlow::Break(());
            }
            regions.push(found);
            ControlFlow::Continue(())
        });
        match walked {
            Ok(_) => Ok(regions),
            Err(_) if !self.process.alive() => Err(MemError::Gone),
            Err(_) => Err(MemError::Unreadable),
        }
    }
}
