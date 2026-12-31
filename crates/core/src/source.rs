//! Where the bytes come from.
//!
//! The parts of this crate that know what a game client's memory means never
//! read that memory themselves. They ask a [`Source`] for it. The reader
//! program hands them a source that reads a running game client. Tests hand
//! them a made-up one, so every test runs without the game.
//!
//! A source only reads. Nothing in this crate can write to a game client.

/// The memory of one running game client, for reading only.
pub trait Source {
    /// The `len` bytes that start at the address `addr`.
    ///
    /// `None` when any byte of that range could not be read: all of the
    /// range, or nothing.
    fn read(&self, addr: u64, len: usize) -> Option<Vec<u8>>;

    /// The address at which the game's program image starts in this client.
    /// Every image offset in the table of builds counts from here.
    fn image_base(&self) -> u64;
}

/// What a piece of work asks of a [`Source`]: how many reads, and how many
/// bytes in all. A read that could not be answered counts like any other,
/// with the bytes it asked for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Cost {
    /// How many times the source was asked.
    pub reads: usize,
    /// How many bytes it was asked for, all reads together.
    pub bytes: usize,
}

impl Cost {
    /// This cost and `other` together.
    pub const fn plus(self, other: Cost) -> Cost {
        Cost {
            reads: self.reads.saturating_add(other.reads),
            bytes: self.bytes.saturating_add(other.bytes),
        }
    }

    /// Whether this cost is no more than `most`, in reads and in bytes.
    pub const fn within(self, most: Cost) -> bool {
        self.reads <= most.reads && self.bytes <= most.bytes
    }
}

/// The number that lies at `at` in `bytes` and is `size` bytes long, low
/// byte first.
///
/// `None` when `size` is not 1, 2, 4 or 8, and when `bytes` ends before the
/// number does. It never panics.
pub fn number_at(bytes: &[u8], at: usize, size: usize) -> Option<u64> {
    if !matches!(size, 1 | 2 | 4 | 8) {
        return None;
    }
    let part = bytes.get(at..at.checked_add(size)?)?;
    let number = part
        .iter()
        .rev()
        .fold(0, |number, byte| (number << 8) | u64::from(*byte));
    Some(number)
}

/// The eight-byte number at `at` in `bytes`. An address is such a number.
pub fn u64_at(bytes: &[u8], at: usize) -> Option<u64> {
    number_at(bytes, at, 8)
}

/// Made-up game clients, for tests and for a stand-in game.
///
/// This part is compiled only for this crate's own tests, and for a crate
/// that asks for the feature `testkit`.
#[cfg(any(test, feature = "testkit"))]
pub mod testkit {
    use super::{Cost, Source};
    use crate::builds::{self, BagFields, Build, CharacterFields, Field, ItemFields};
    use std::cell::{Cell, RefCell};
    use std::collections::BTreeMap;

    /// A source made of blocks of bytes at chosen addresses. It counts what
    /// it is asked for.
    ///
    /// A read is answered only when every byte of its range lies in some
    /// block. Blocks that lie side by side read as one stretch of memory.
    /// The one byte at the highest address there is can never be read.
    #[derive(Clone, Debug)]
    pub struct FakeSource {
        image_base: u64,
        /// Each block under its first address. No two blocks share a byte,
        /// none is empty, and none reaches the highest address.
        blocks: BTreeMap<u64, Vec<u8>>,
        cost: Cell<Cost>,
        asked: RefCell<Vec<(u64, usize)>>,
    }

    impl FakeSource {
        /// A source with no memory at all, whose program image starts at
        /// `image_base`.
        pub fn new(image_base: u64) -> FakeSource {
            FakeSource {
                image_base,
                blocks: BTreeMap::new(),
                cost: Cell::new(Cost::default()),
                asked: RefCell::new(Vec::new()),
            }
        }

        /// Lays `bytes` at `addr`, over whatever lay there before. Bytes that
        /// would lie at or past the highest address are left out.
        pub fn put(&mut self, addr: u64, bytes: &[u8]) {
            let room = usize::try_from(u64::MAX - addr).unwrap_or(usize::MAX);
            let bytes: Vec<u8> = bytes.iter().copied().take(room).collect();
            if bytes.is_empty() {
                return;
            }
            self.cut(addr, bytes.len());
            self.blocks.insert(addr, bytes);
        }

        /// Makes the `len` bytes from `addr` unreadable. A read that touches
        /// one of them gets nothing from then on.
        pub fn cut(&mut self, addr: u64, len: usize) {
            if len == 0 {
                return;
            }
            let end = addr.saturating_add(len as u64);
            // Blocks share no byte. So the ones that reach into the range
            // are the last ones that start below its end.
            let touched: Vec<u64> = self
                .blocks
                .range(..end)
                .rev()
                .take_while(|(start, block)| **start + block.len() as u64 > addr)
                .map(|(start, _)| *start)
                .collect();
            for start in touched {
                let Some(block) = self.blocks.remove(&start) else {
                    continue;
                };
                // What lies before the range stays, and what lies after it.
                let before = usize::try_from(addr.saturating_sub(start)).unwrap_or(usize::MAX);
                let after = usize::try_from(end - start).unwrap_or(usize::MAX);
                if let Some(kept) = block.get(..before).filter(|kept| !kept.is_empty()) {
                    self.blocks.insert(start, kept.to_vec());
                }
                if let Some(kept) = block.get(after..).filter(|kept| !kept.is_empty()) {
                    self.blocks.insert(end, kept.to_vec());
                }
            }
        }

        /// Every block: its first address and its length, lowest address
        /// first.
        pub fn spans(&self) -> Vec<(u64, usize)> {
            self.blocks
                .iter()
                .map(|(start, block)| (*start, block.len()))
                .collect()
        }

        /// What this source was asked for since it was made, or since
        /// [`FakeSource::count_anew`].
        pub fn cost(&self) -> Cost {
            self.cost.get()
        }

        /// Every range this source was asked for, in order: the address and
        /// the length.
        pub fn asked(&self) -> Vec<(u64, usize)> {
            self.asked.borrow().clone()
        }

        /// Forgets what was asked so far. The memory stays as it is.
        pub fn count_anew(&self) {
            self.cost.set(Cost::default());
            self.asked.borrow_mut().clear();
        }
    }

    impl Source for FakeSource {
        fn read(&self, addr: u64, len: usize) -> Option<Vec<u8>> {
            let asked = Cost {
                reads: 1,
                bytes: len,
            };
            self.cost.set(self.cost.get().plus(asked));
            self.asked.borrow_mut().push((addr, len));
            let end = addr.checked_add(len as u64)?;
            let mut bytes = Vec::new();
            let mut at = addr;
            while at < end {
                // The block that holds the byte at `at`, if one does.
                let (start, block) = self.blocks.range(..=at).next_back()?;
                let skip = usize::try_from(at - start).ok()?;
                let rest = block.get(skip..).filter(|rest| !rest.is_empty())?;
                let wanted = usize::try_from(end - at).unwrap_or(usize::MAX);
                let part = rest.get(..wanted).unwrap_or(rest);
                bytes.extend_from_slice(part);
                at += part.len() as u64;
            }
            Some(bytes)
        }

        fn image_base(&self) -> u64 {
            self.image_base
        }
    }

    /// One item of a made-up client: the numbers an item's record holds.
    /// Each has the name the table of builds gives its field.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub struct WorldItem {
        pub uid: u64,
        pub type_id: u64,
        pub plus: u64,
        pub dura: u64,
        pub max_dura: u64,
        pub socket1: u64,
        pub socket2: u64,
        pub enchant: u64,
        pub legendary_mark: u64,
        pub legendary: u64,
        pub effect: u64,
    }

    /// A made-up game client of one build: a program image with its root,
    /// the own character's record, a bag with items and the worn pieces,
    /// each laid out where the build's numbers say.
    ///
    /// Set the members, then ask for [`World::source`] or [`World::blocks`].
    /// A number that does not fit its field keeps its low bytes. A name that
    /// does not fit its field is cut.
    ///
    /// Every place the build's numbers name is laid out, also one graded as
    /// a guess. So a test can show that a reader leaves such a place alone.
    /// The one exception: a place more than 64 KiB into a record is left
    /// out. No build of the table has one.
    #[derive(Clone, Debug)]
    pub struct World {
        /// The build whose numbers the layout follows.
        pub build: Build,
        /// Where the program image starts.
        pub image_base: u64,
        /// The place the root leads to. It holds the record's address.
        pub holder: u64,
        /// Where the own character's record lies.
        pub record: u64,
        /// From here on lie the bag's list, then the items.
        pub heap: u64,
        /// The character's id.
        pub uid: u64,
        /// The character's name, as bytes. No zero byte is needed at its
        /// end: the rest of the name's field is zero.
        pub name: Vec<u8>,
        /// The character's level.
        pub level: u64,
        /// The silver the character carries.
        pub silver: u64,
        /// The id of the map the character stands on, 0 for none.
        pub map_id: u64,
        /// The time stamp and the size of image in the program image's
        /// header. `None`: the image has no header.
        pub image: Option<(u32, u32)>,
        /// The items in the bag, first to last.
        pub bag: Vec<WorldItem>,
        /// Which entry of the bag's list leads to the first item.
        pub bag_first: u64,
        /// The worn pieces, in the order of [`builds::WORN_PLACES`].
        pub worn: [Option<WorldItem>; 8],
    }

    /// No record of a made-up client is longer than this.
    const RECORD_MOST: usize = 0x1_0000;

    /// Writes `bytes` into `record` at `at`. The record grows as needed,
    /// with zero bytes. Nothing is written past [`RECORD_MOST`].
    fn lay(record: &mut Vec<u8>, at: u32, bytes: &[u8]) {
        let Ok(at) = usize::try_from(at) else { return };
        let Some(end) = at.checked_add(bytes.len()) else {
            return;
        };
        if end > RECORD_MOST {
            return;
        }
        if record.len() < end {
            record.resize(end, 0);
        }
        if let Some(place) = record.get_mut(at..end) {
            place.copy_from_slice(bytes);
        }
    }

    /// Writes `value` into `field` of `record`, low byte first. A value
    /// longer than the field is cut. A shorter one is followed by zero
    /// bytes.
    fn lay_field(record: &mut Vec<u8>, field: &Field, value: &[u8]) {
        let Ok(size) = usize::try_from(field.size) else {
            return;
        };
        if size > RECORD_MOST {
            return;
        }
        let mut bytes = vec![0; size];
        for (to, from) in bytes.iter_mut().zip(value) {
            *to = *from;
        }
        lay(record, field.offset, &bytes);
    }

    /// Writes the number `value` into `field` of `record`.
    fn lay_number(record: &mut Vec<u8>, field: &Field, value: u64) {
        lay_field(record, field, &value.to_le_bytes());
    }

    /// Adds zero bytes to `record` up to the next multiple of `step`.
    fn pad(record: &mut Vec<u8>, step: usize) {
        record.resize(record.len().div_ceil(step) * step, 0);
    }

    /// An address and, right after it, the address 16 bytes below it. The
    /// game keeps a record's address this way at every place CCOmem reads
    /// one from.
    fn pair(addr: u64) -> Vec<u8> {
        [addr.to_le_bytes(), addr.wrapping_sub(16).to_le_bytes()].concat()
    }

    impl World {
        /// A client of `build` with a character named Alpha, an empty bag
        /// and nothing worn, at made-up addresses.
        pub fn new(build: &Build) -> World {
            World {
                build: *build,
                image_base: builds::IMAGE_BASE,
                holder: 0,
                record: 0,
                heap: 0,
                uid: 1_000_101,
                name: b"Alpha".to_vec(),
                level: 120,
                silver: 54_321,
                map_id: 0,
                image: build.image,
                bag: Vec::new(),
                bag_first: 0,
                worn: [None; 8],
            }
            .based_at(0x0000_0200_0000_0000)
        }

        /// The same client with everything but the program image moved to
        /// the stretch of memory that starts at `start`.
        pub fn based_at(mut self, start: u64) -> World {
            self.holder = start.wrapping_add(0x40);
            self.record = start.wrapping_add(0x1000);
            self.heap = start.wrapping_add(0x2_0000);
            self
        }

        /// The same client with another character.
        pub fn character(mut self, uid: u64, name: &str, level: u64, silver: u64) -> World {
            self.uid = uid;
            self.name = name.as_bytes().to_vec();
            self.level = level;
            self.silver = silver;
            self
        }

        /// Where the root lies: eight bytes of the program image.
        pub fn root_slot(&self) -> u64 {
            self.image_base.wrapping_add(u64::from(self.build.root))
        }

        /// How many entries the bag's list has: none for an empty bag, else
        /// at least eight, and room for every item.
        pub fn bag_list_len(&self) -> u64 {
            match self.bag.len() {
                0 => 0,
                items => items.checked_next_power_of_two().unwrap_or(items).max(8) as u64,
            }
        }

        /// Where the bag's list lies.
        pub fn bag_list(&self) -> u64 {
            self.heap
        }

        /// Where the entry of the bag's list for item `index` points: a
        /// place that holds the address of that item's record.
        pub fn bag_place(&self, index: usize) -> u64 {
            // The places follow the list, after 16 bytes that hold nothing.
            let list = self.bag_list_len().wrapping_mul(8);
            let places = self.heap.wrapping_add(list).wrapping_add(16);
            places.wrapping_add((index as u64).wrapping_mul(16))
        }

        /// Where the record of the bag's item `index` lies.
        pub fn bag_item(&self, index: usize) -> u64 {
            // The records follow the places. In front of each lie 16 bytes
            // that hold nothing.
            let records = self.bag_place(self.bag.len()).wrapping_add(16);
            records.wrapping_add((index as u64).wrapping_mul(self.item_pitch()))
        }

        /// Where the record of the piece worn at `place` lies, if one is
        /// worn there. The worn pieces follow the bag's items.
        pub fn worn_item(&self, place: usize) -> u64 {
            self.bag_item(self.bag.len().wrapping_add(place))
        }

        /// The whole client as blocks of bytes: the address of each and what
        /// lies there. No two blocks share a byte as long as the members
        /// keep the image, the holder, the record and the heap apart.
        pub fn blocks(&self) -> Vec<(u64, Vec<u8>)> {
            let mut blocks = vec![
                (self.root_slot(), self.holder.to_le_bytes().to_vec()),
                (self.holder, pair(self.record)),
                (self.record, self.record_bytes()),
                self.map_block(),
            ];
            blocks.extend(self.header_blocks());
            let Build {
                bag, item, worn, ..
            } = &self.build;
            let entries = self.bag_list_len();
            if bag.is_some() && entries > 0 {
                // The list: one entry for each item, from `bag_first` on.
                // After the last entry comes the first again.
                let mut list = vec![0; self.bag_list_len().wrapping_mul(8) as usize];
                for index in 0..self.bag.len() {
                    let entry = (self.bag_first % entries + index as u64) % entries;
                    let at = (entry as usize).wrapping_mul(8);
                    if let Some(place) = list.get_mut(at..at.wrapping_add(8)) {
                        place.copy_from_slice(&self.bag_place(index).to_le_bytes());
                    }
                    blocks.push((self.bag_place(index), pair(self.bag_item(index))));
                }
                blocks.push((self.bag_list(), list));
            }
            let Some(fields) = item else { return blocks };
            if bag.is_some() {
                for (index, item) in self.bag.iter().enumerate() {
                    blocks.push((self.bag_item(index), self.item_bytes(fields, item)));
                }
            }
            if worn.is_some() {
                for (place, item) in self.worn.iter().enumerate() {
                    if let Some(item) = item {
                        blocks.push((self.worn_item(place), self.item_bytes(fields, item)));
                    }
                }
            }
            blocks
        }

        /// The map object in the program image: what tells it, and the id.
        fn map_block(&self) -> (u64, Vec<u8>) {
            let map = &self.build.map;
            let mut object = Vec::new();
            let tell = self.image_base.wrapping_add(u64::from(map.tell));
            lay(&mut object, 0, &tell.to_le_bytes());
            lay_number(&mut object, &map.id, self.map_id);
            let at = self.image_base.wrapping_add(u64::from(map.object));
            (at, object)
        }

        /// The parts of the program image's header that tell a build.
        fn header_blocks(&self) -> Vec<(u64, Vec<u8>)> {
            let Some((stamp, size)) = self.image else {
                return Vec::new();
            };
            let mut header = vec![0; 0x60];
            lay(&mut header, 0, b"PE\0\0");
            lay(&mut header, 0x08, &stamp.to_le_bytes());
            lay(&mut header, 0x50, &size.to_le_bytes());
            let place = 0x80_u32.to_le_bytes().to_vec();
            vec![
                (self.image_base.wrapping_add(0x3C), place),
                (self.image_base.wrapping_add(0x80), header),
            ]
        }

        /// Lays the whole client into `source`, over whatever lay there.
        pub fn lay_into(&self, source: &mut FakeSource) {
            for (addr, bytes) in self.blocks() {
                source.put(addr, &bytes);
            }
        }

        /// The whole client as a source.
        pub fn source(&self) -> FakeSource {
            let mut source = FakeSource::new(self.image_base);
            self.lay_into(&mut source);
            source
        }

        /// The own character's record.
        fn record_bytes(&self) -> Vec<u8> {
            let Build {
                name: _,
                image: _,
                tell,
                root: _,
                self_ptrs,
                character,
                map: _,
                bag,
                item: _,
                worn,
            } = &self.build;
            let mut record = Vec::new();
            let tell = self.image_base.wrapping_add(u64::from(*tell));
            lay(&mut record, 0, &tell.to_le_bytes());
            let CharacterFields {
                uid,
                name,
                level,
                silver,
            } = character;
            lay_number(&mut record, uid, self.uid);
            lay_field(&mut record, name, &self.name);
            lay_number(&mut record, level, self.level);
            lay_number(&mut record, silver, self.silver);
            if let Some(BagFields {
                list,
                list_len,
                first,
                count,
            }) = bag
            {
                // An empty bag has no list at all.
                let at = match self.bag.len() {
                    0 => 0,
                    _ => self.bag_list(),
                };
                lay_number(&mut record, list, at);
                lay_number(&mut record, list_len, self.bag_list_len());
                lay_number(&mut record, first, self.bag_first);
                lay_number(&mut record, count, self.bag.len() as u64);
            }
            if let Some(places) = worn {
                // Each place holds the piece's address and, right after it,
                // the address 16 bytes below. Both are 0 for nothing worn.
                for ((place, field), piece) in places.iter().enumerate().zip(&self.worn) {
                    let both = match piece {
                        Some(_) => pair(self.worn_item(place)),
                        None => vec![0; 16],
                    };
                    lay_field(&mut record, field, &both);
                    if let Some(after) = field.offset.checked_add(field.size) {
                        lay(&mut record, after, both.get(8..).unwrap_or(&[]));
                    }
                }
            }
            for offset in *self_ptrs {
                lay(&mut record, *offset, &self.record.to_le_bytes());
            }
            pad(&mut record, 16);
            record
        }

        /// The record of one item.
        fn item_bytes(&self, fields: &ItemFields, item: &WorldItem) -> Vec<u8> {
            let ItemFields {
                tell,
                uid,
                type_id,
                plus,
                dura,
                max_dura,
                socket1,
                socket2,
                enchant,
                legendary_mark,
                legendary,
                effect,
            } = fields;
            let mut record = Vec::new();
            let tell = self.image_base.wrapping_add(u64::from(*tell));
            lay(&mut record, 0, &tell.to_le_bytes());
            let numbers = [
                (uid, item.uid),
                (type_id, item.type_id),
                (plus, item.plus),
                (dura, item.dura),
                (max_dura, item.max_dura),
                (socket1, item.socket1),
                (socket2, item.socket2),
                (enchant, item.enchant),
                (legendary_mark, item.legendary_mark),
                (legendary, item.legendary),
                (effect, item.effect),
            ];
            for (field, value) in numbers {
                lay_number(&mut record, field, value);
            }
            pad(&mut record, 8);
            record
        }

        /// How far apart the records of two items lie: the length of one,
        /// and at least 16 bytes that hold nothing.
        fn item_pitch(&self) -> u64 {
            let len = match &self.build.item {
                Some(fields) => self.item_bytes(fields, &WorldItem::default()).len(),
                None => 0,
            };
            (len.div_ceil(16) * 16 + 16) as u64
        }
    }
}

#[cfg(test)]
mod tests {
    use super::testkit::{FakeSource, World, WorldItem};
    use super::{number_at, u64_at, Cost, Source};
    use crate::builds::{self, BagFields, Build, CharacterFields, Field, Grade, ItemFields};

    /// A small generator of arbitrary numbers, so the tests need no other
    /// crate. The same seed gives the same numbers on every run.
    struct Arbitrary(u64);

    impl Arbitrary {
        fn next(&mut self) -> u64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            self.0
        }

        /// A number below `limit`.
        fn below(&mut self, limit: u64) -> u64 {
            self.next() % limit
        }
    }

    /// The build of the table with this name.
    fn build(name: &str) -> &'static Build {
        builds::all()
            .iter()
            .find(|build| build.name == name)
            .expect("the table has this build")
    }

    /// An item whose eleven numbers all differ, so that two fields laid at
    /// each other's place show.
    fn item(seed: u64) -> WorldItem {
        WorldItem {
            uid: 70_000 + seed,
            type_id: 80_000 + seed,
            plus: 1 + seed,
            dura: 3_000 + seed,
            max_dura: 4_000 + seed,
            socket1: 20 + seed,
            socket2: 30 + seed,
            enchant: 90_000 + seed,
            legendary_mark: 1,
            legendary: 40 + seed,
            effect: 50 + seed,
        }
    }

    /// The number a source holds at `addr`, `size` bytes long.
    fn held(source: &FakeSource, addr: u64, size: usize) -> u64 {
        let bytes = source.read(addr, size).expect("this place can be read");
        number_at(&bytes, 0, size).expect("this is a number's size")
    }

    #[test]
    fn numbers_are_read_low_byte_first() {
        let bytes = [0x01, 0x02, 0x03, 0x04, 0x05, 0x06, 0x07, 0x08, 0x09];
        assert_eq!(number_at(&bytes, 0, 1), Some(0x01));
        assert_eq!(number_at(&bytes, 0, 2), Some(0x0201));
        assert_eq!(number_at(&bytes, 0, 4), Some(0x0403_0201));
        assert_eq!(number_at(&bytes, 0, 8), Some(0x0807_0605_0403_0201));
        assert_eq!(number_at(&bytes, 1, 8), Some(0x0908_0706_0504_0302));
        assert_eq!(number_at(&bytes, 8, 1), Some(0x09));
        assert_eq!(number_at(&bytes, 7, 2), Some(0x0908));
        assert_eq!(u64_at(&bytes, 0), Some(0x0807_0605_0403_0201));
        assert_eq!(u64_at(&bytes, 1), Some(0x0908_0706_0504_0302));
        assert_eq!(number_at(&[0xFF; 8], 0, 8), Some(u64::MAX));
    }

    #[test]
    fn a_number_past_the_end_is_none() {
        let bytes = [0xAA; 9];
        assert_eq!(number_at(&bytes, 0, 8), Some(0xAAAA_AAAA_AAAA_AAAA));
        assert_eq!(number_at(&bytes, 2, 8), None);
        assert_eq!(number_at(&bytes, 8, 2), None);
        assert_eq!(number_at(&bytes, 9, 1), None);
        assert_eq!(number_at(&bytes, usize::MAX, 1), None);
        assert_eq!(number_at(&bytes, usize::MAX - 3, 8), None);
        assert_eq!(number_at(&[], 0, 1), None);
        assert_eq!(u64_at(&bytes, 2), None);
        assert_eq!(u64_at(&[], 0), None);
    }

    #[test]
    fn only_four_sizes_are_numbers() {
        let bytes = [0x11; 64];
        for size in 0..=64 {
            let known = matches!(size, 1 | 2 | 4 | 8);
            assert_eq!(number_at(&bytes, 0, size).is_some(), known, "{size}");
        }
        assert_eq!(number_at(&bytes, 0, usize::MAX), None);
    }

    #[test]
    fn no_slice_makes_the_helpers_panic() {
        let mut arbitrary = Arbitrary(0x2545_F491_4F6C_DD1D);
        let mut answered = 0;
        for round in 0..20_000 {
            let len = arbitrary.below(40) as usize;
            let bytes: Vec<u8> = (0..len).map(|_| arbitrary.next() as u8).collect();
            // Places in and near the slice, and now and then anywhere.
            let at = match round % 8 {
                0 => arbitrary.next() as usize,
                1 => usize::MAX - arbitrary.below(16) as usize,
                _ => arbitrary.below(32) as usize,
            };
            let size = match round % 5 {
                0 => arbitrary.next() as usize,
                _ => arbitrary.below(10) as usize,
            };
            // The same number, worked out the slow way.
            let fits = at.checked_add(size).is_some_and(|end| end <= bytes.len());
            let slow = (matches!(size, 1 | 2 | 4 | 8) && fits).then(|| {
                (0..size).fold(0u64, |sum, index| {
                    sum + (u64::from(bytes[at + index]) << (8 * index))
                })
            });
            assert_eq!(number_at(&bytes, at, size), slow);
            assert_eq!(u64_at(&bytes, at), number_at(&bytes, at, 8));
            answered += usize::from(slow.is_some());
        }
        assert!(answered > 1_000, "only {answered} numbers were in reach");
    }

    #[test]
    fn costs_add_up() {
        let small = Cost {
            reads: 2,
            bytes: 24,
        };
        let large = Cost {
            reads: 5,
            bytes: 100,
        };
        assert_eq!(
            small.plus(large),
            Cost {
                reads: 7,
                bytes: 124
            }
        );
        assert_eq!(small.plus(Cost::default()), small);
        // A sum too large for a number stays at the largest number.
        let most = Cost {
            reads: usize::MAX,
            bytes: usize::MAX - 1,
        };
        assert_eq!(
            most.plus(small),
            Cost {
                reads: usize::MAX,
                bytes: usize::MAX
            }
        );
    }

    #[test]
    fn a_cost_is_within_one_no_smaller() {
        let most = Cost {
            reads: 5,
            bytes: 100,
        };
        assert!(most.within(most));
        assert!(Cost::default().within(most));
        assert!(Cost {
            reads: 5,
            bytes: 99
        }
        .within(most));
        assert!(!Cost {
            reads: 6,
            bytes: 100
        }
        .within(most));
        assert!(!Cost {
            reads: 5,
            bytes: 101
        }
        .within(most));
        assert!(!Cost { reads: 6, bytes: 0 }.within(most));
        assert!(!Cost {
            reads: 0,
            bytes: 101
        }
        .within(most));
    }

    #[test]
    fn a_read_is_all_or_nothing() {
        let mut source = FakeSource::new(0x1000);
        assert_eq!(source.image_base(), 0x1000);
        let bytes: Vec<u8> = (10..26).collect();
        source.put(0x5000, &bytes);
        assert_eq!(source.read(0x5000, 16), Some(bytes.clone()));
        assert_eq!(source.read(0x5004, 8), Some(bytes[4..12].to_vec()));
        assert_eq!(source.read(0x500F, 1), Some(vec![25]));
        // One byte too far at either end, and nothing is read.
        assert_eq!(source.read(0x5000, 17), None);
        assert_eq!(source.read(0x4FFF, 2), None);
        assert_eq!(source.read(0x5010, 1), None);
        assert_eq!(source.read(0x9000, 4), None);
        assert_eq!(source.read(0, 8), None);
    }

    #[test]
    fn blocks_side_by_side_read_as_one() {
        let mut source = FakeSource::new(0);
        source.put(0x5008, &[5, 6, 7, 8]);
        source.put(0x5000, &[1, 2, 3, 4]);
        source.put(0x5004, &[9, 9, 9, 9]);
        assert_eq!(
            source.read(0x5000, 12),
            Some(vec![1, 2, 3, 4, 9, 9, 9, 9, 5, 6, 7, 8])
        );
        assert_eq!(source.read(0x5002, 8), Some(vec![3, 4, 9, 9, 9, 9, 5, 6]));
        assert_eq!(source.spans().len(), 3);
        // A gap of one byte, and a read across it gets nothing.
        source.put(0x500D, &[7]);
        assert_eq!(source.read(0x500D, 1), Some(vec![7]));
        assert_eq!(source.read(0x5008, 6), None);
        assert_eq!(source.read(0x500C, 2), None);
    }

    #[test]
    fn later_bytes_lie_over_earlier_ones() {
        let mut source = FakeSource::new(0);
        source.put(0x5000, &[1; 16]);
        source.put(0x5004, &[2; 4]);
        assert_eq!(
            source.read(0x5000, 16),
            Some(vec![1, 1, 1, 1, 2, 2, 2, 2, 1, 1, 1, 1, 1, 1, 1, 1])
        );
        // Over the end of one block and the start of the next.
        source.put(0x5010, &[3; 8]);
        source.put(0x500E, &[4; 4]);
        assert_eq!(
            source.read(0x500C, 12),
            Some(vec![1, 1, 4, 4, 4, 4, 3, 3, 3, 3, 3, 3])
        );
        // Over several blocks at once, and past them.
        source.put(0x4FFE, &[5; 0x1C]);
        assert_eq!(source.read(0x4FFE, 0x1C), Some(vec![5; 0x1C]));
        assert_eq!(source.spans(), vec![(0x4FFE, 0x1C)]);
        // Nothing at all changes nothing.
        source.put(0x5000, &[]);
        source.put(0x8000, &[]);
        assert_eq!(source.spans(), vec![(0x4FFE, 0x1C)]);
    }

    #[test]
    fn a_cut_range_cannot_be_read() {
        let mut source = FakeSource::new(0);
        let bytes: Vec<u8> = (0..16).collect();
        source.put(0x5000, &bytes);
        source.cut(0x5004, 4);
        assert_eq!(source.read(0x5000, 4), Some(vec![0, 1, 2, 3]));
        assert_eq!(source.read(0x5008, 8), Some(bytes[8..].to_vec()));
        assert_eq!(source.read(0x5004, 1), None);
        assert_eq!(source.read(0x5007, 1), None);
        assert_eq!(source.read(0x5003, 2), None);
        assert_eq!(source.read(0x5007, 2), None);
        assert_eq!(source.read(0x5000, 16), None);
        assert_eq!(source.spans(), vec![(0x5000, 4), (0x5008, 8)]);
        // A cut of nothing, and a cut where nothing lies, change nothing.
        source.cut(0x5000, 0);
        source.cut(0x6000, 64);
        source.cut(0x4000, 0x1000);
        source.cut(0x5004, 4);
        assert_eq!(source.spans(), vec![(0x5000, 4), (0x5008, 8)]);
        // A cut over everything, and past both ends.
        source.cut(0x4000, 0x4000);
        assert_eq!(source.spans(), vec![]);
        assert_eq!(source.read(0x5000, 1), None);
    }

    #[test]
    fn every_read_is_counted() {
        let mut source = FakeSource::new(0);
        source.put(0x5000, &[0; 32]);
        assert_eq!(source.cost(), Cost::default());
        assert_eq!(source.asked(), vec![]);
        assert!(source.read(0x5000, 8).is_some());
        assert!(source.read(0x5010, 16).is_some());
        // A read that gets nothing counts too, with what it asked for.
        assert!(source.read(0x7000, 4).is_none());
        assert!(source.read(0x501F, 2).is_none());
        assert_eq!(
            source.cost(),
            Cost {
                reads: 4,
                bytes: 30
            }
        );
        assert_eq!(
            source.asked(),
            vec![(0x5000, 8), (0x5010, 16), (0x7000, 4), (0x501F, 2)]
        );
        source.count_anew();
        assert_eq!(source.cost(), Cost::default());
        assert_eq!(source.asked(), vec![]);
        assert!(source.read(0x5000, 32).is_some(), "the memory stays");
        assert_eq!(
            source.cost(),
            Cost {
                reads: 1,
                bytes: 32
            }
        );
        // A copy of the source counts for itself.
        let copy = source.clone();
        assert!(copy.read(0x5000, 1).is_some());
        assert_eq!(source.cost().reads, 1);
        assert_eq!(copy.cost().reads, 2);
    }

    #[test]
    fn a_read_of_nothing_at_all() {
        let mut source = FakeSource::new(0);
        source.put(0x5000, &[1, 2, 3]);
        // Nothing can be unreadable in a range of no bytes.
        assert_eq!(source.read(0x5000, 0), Some(vec![]));
        assert_eq!(source.read(0x9000, 0), Some(vec![]));
        assert_eq!(source.cost(), Cost { reads: 2, bytes: 0 });
    }

    #[test]
    fn a_huge_read_gets_nothing() {
        let mut source = FakeSource::new(0);
        source.put(0x5000, &[1; 64]);
        assert_eq!(source.read(0x5000, usize::MAX), None);
        assert_eq!(source.read(0x5000, usize::MAX / 2), None);
        assert_eq!(source.read(0, usize::MAX), None);
        assert_eq!(source.read(u64::MAX, 2), None);
        assert_eq!(source.read(u64::MAX - 7, 9), None);
        assert_eq!(source.cost().reads, 5);
        assert_eq!(source.cost().bytes, usize::MAX, "the count stops there");
        assert_eq!(source.read(0x5000, 64), Some(vec![1; 64]));
    }

    #[test]
    fn the_top_of_memory_does_not_wrap() {
        let mut source = FakeSource::new(0);
        // Eight bytes from four below the top: only what fits is laid, and
        // nothing comes back in at address 0.
        source.put(u64::MAX - 3, &[1, 2, 3, 4, 5, 6, 7, 8]);
        assert_eq!(source.read(u64::MAX - 3, 3), Some(vec![1, 2, 3]));
        assert_eq!(source.read(0, 1), None);
        assert_eq!(source.read(u64::MAX - 3, 8), None);
        assert_eq!(source.spans(), vec![(u64::MAX - 3, 3)]);
        source.cut(u64::MAX - 2, usize::MAX);
        assert_eq!(source.spans(), vec![(u64::MAX - 3, 1)]);
        source.put(u64::MAX, &[9]);
        assert_eq!(source.spans(), vec![(u64::MAX - 3, 1)]);
    }

    #[test]
    fn a_world_lies_where_its_build_says() {
        // Build 1108's numbers are written out here and not read from the
        // table. A world that followed other numbers would fail.
        let mut world = World::new(build("1108")).character(1_000_202, "Bravo", 77, 65_432);
        world.bag = vec![item(1), item(2)];
        world.worn[2] = Some(item(3));
        let source = world.source();
        let image = 0x1_4000_0000;
        assert_eq!(source.image_base(), image);
        assert_eq!(world.image_base, image);
        // From the root to the record.
        assert_eq!(world.root_slot(), image + 0xCA_3C28);
        assert_eq!(held(&source, image + 0xCA_3C28, 8), world.holder);
        assert_eq!(held(&source, world.holder, 8), world.record);
        assert_eq!(held(&source, world.holder + 8, 8), world.record - 16);
        // The record.
        let record = |offset: u64, size: usize| held(&source, world.record + offset, size);
        assert_eq!(record(0, 8), image + 0x9B_CB08);
        assert_eq!(record(0x08, 8), world.record);
        assert_eq!(record(0xB30, 8), world.record);
        assert_eq!(record(0xB0, 4), 1_000_202);
        assert_eq!(
            source.read(world.record + 0xDC, 32),
            Some([b"Bravo".as_slice(), &[0; 27]].concat())
        );
        assert_eq!(record(0x7E8, 4), 77);
        assert_eq!(record(0xBC0, 4), 65_432);
        // The bag: its list, how long the list is, where it starts, how
        // many items.
        assert_eq!(record(0xCB8, 8), world.bag_list());
        assert_eq!(record(0xCC0, 8), 8);
        assert_eq!(record(0xCC8, 8), 0);
        assert_eq!(record(0xCD0, 8), 2);
        assert_eq!(world.bag_list_len(), 8);
        assert_eq!(held(&source, world.bag_list(), 8), world.bag_place(0));
        assert_eq!(held(&source, world.bag_list() + 8, 8), world.bag_place(1));
        assert_eq!(source.read(world.bag_list() + 16, 48), Some(vec![0; 48]));
        assert_eq!(held(&source, world.bag_place(1), 8), world.bag_item(1));
        assert_eq!(
            held(&source, world.bag_place(1) + 8, 8),
            world.bag_item(1) - 16
        );
        // An item's record.
        let second = |offset: u64, size: usize| held(&source, world.bag_item(1) + offset, size);
        assert_eq!(second(0, 8), image + 0x9B_D520);
        assert_eq!(second(0x08, 4), 70_002);
        assert_eq!(second(0x10, 4), 80_002);
        assert_eq!(second(0x62, 2), 3_002);
        assert_eq!(second(0x64, 2), 4_002);
        assert_eq!(second(0x67, 1), 22);
        assert_eq!(second(0x68, 1), 32);
        assert_eq!(second(0x69, 1), 52);
        assert_eq!(second(0x6B, 1), 3);
        assert_eq!(second(0xBC, 4), 90_002);
        assert_eq!(second(0xE0, 1), 1);
        assert_eq!(second(0xE4, 4), 42);
        assert_eq!(held(&source, world.bag_item(0) + 0x08, 4), 70_001);
        // The worn pieces: the third place holds one, the others nothing.
        for place in 0..8 {
            let slot = 0xD18 + 16 * place;
            if place == 2 {
                assert_eq!(record(slot, 8), world.worn_item(2));
                assert_eq!(record(slot + 8, 8), world.worn_item(2) - 16);
            } else {
                assert_eq!(record(slot, 8), 0, "place {place}");
                assert_eq!(record(slot + 8, 8), 0, "place {place}");
            }
        }
        assert_eq!(held(&source, world.worn_item(2), 8), image + 0x9B_D520);
        assert_eq!(held(&source, world.worn_item(2) + 0x08, 4), 70_003);
        assert_eq!(held(&source, world.worn_item(2) + 0x69, 1), 53);
    }

    /// What a plain walk through a source finds of a world.
    struct Walked {
        /// The character's id, level and silver.
        numbers: Vec<u64>,
        /// The bytes of the name's field.
        name: Vec<u8>,
        /// The id of every item in the bag, first to last.
        bag: Vec<u64>,
        /// The id of the piece worn at each place, 0 for nothing.
        worn: Vec<u64>,
    }

    /// Walks through a source by the table's numbers alone. `None` when the
    /// build has no numbers for something the walk came to need.
    fn walk(source: &FakeSource, build: &Build) -> Option<Walked> {
        let image = source.image_base();
        let holder = held(source, image + u64::from(build.root), 8);
        let record = held(source, holder, 8);
        assert_eq!(held(source, holder + 8, 8), record - 16);
        assert_eq!(held(source, record, 8), image + u64::from(build.tell));
        for offset in build.self_ptrs {
            assert_eq!(held(source, record + u64::from(*offset), 8), record);
        }
        let number = |field: Field| {
            held(
                source,
                record + u64::from(field.offset),
                field.size as usize,
            )
        };
        let CharacterFields {
            uid,
            name,
            level,
            silver,
        } = build.character;
        let numbers = vec![number(uid), number(level), number(silver)];
        let name = source.read(record + u64::from(name.offset), name.size as usize)?;
        let id_of = |at: u64| {
            let item: ItemFields = build.item?;
            assert_eq!(held(source, at, 8), image + u64::from(item.tell));
            Some(held(
                source,
                at + u64::from(item.uid.offset),
                item.uid.size as usize,
            ))
        };
        let mut bag = Vec::new();
        if let Some(BagFields {
            list,
            list_len,
            first,
            count,
        }) = build.bag
        {
            let (list, list_len, first) = (number(list), number(list_len), number(first));
            for index in 0..number(count) {
                let place = held(source, list + ((first + index) % list_len) * 8, 8);
                let at = held(source, place, 8);
                assert_eq!(held(source, place + 8, 8), at - 16);
                bag.push(id_of(at)?);
            }
        }
        let mut worn = Vec::new();
        if let Some(places) = build.worn {
            for place in places {
                let at = number(place);
                worn.push(if at == 0 { 0 } else { id_of(at)? });
            }
        }
        Some(Walked {
            numbers,
            name,
            bag,
            worn,
        })
    }

    #[test]
    fn every_build_can_be_laid_out() {
        assert!(!builds::all().is_empty());
        for build in builds::all() {
            let mut world = World::new(build).character(1_000_303, "Charlie", 99, 7);
            world.bag = (1..=40).map(item).collect();
            world.bag_first = 1;
            world.worn[0] = Some(item(41));
            world.worn[7] = Some(item(48));
            let source = world.source();
            let walked = walk(&source, build).expect("a whole world");
            let Walked {
                numbers,
                name,
                bag,
                worn,
            } = walked;
            assert_eq!(numbers, vec![1_000_303, 99, 7], "build {}", build.name);
            assert_eq!(&name[..8], b"Charlie\0", "build {}", build.name);
            // A build without the bag's or the worn places' numbers gets
            // neither laid out.
            let ids: Vec<u64> = (70_001..=70_040).collect();
            let said = if build.bag.is_some() { ids } else { vec![] };
            assert_eq!(bag, said, "build {}", build.name);
            let said = if build.worn.is_some() {
                vec![70_041, 0, 0, 0, 0, 0, 0, 70_048]
            } else {
                vec![]
            };
            assert_eq!(worn, said, "build {}", build.name);
            if build.bag.is_some() {
                assert_eq!(world.bag_list_len(), 64);
            }
            if build.bag.is_none() && build.worn.is_none() {
                // Only the way to the record, the record itself and the map.
                assert_eq!(world.blocks().len(), 4, "build {}", build.name);
            }
            // No block lies over another, and the source holds each as laid.
            let mut blocks: Vec<(u64, usize)> = world
                .blocks()
                .iter()
                .map(|(addr, bytes)| (*addr, bytes.len()))
                .collect();
            blocks.sort();
            for pair in blocks.windows(2) {
                let end = pair[0].0 + pair[0].1 as u64;
                assert!(end <= pair[1].0, "build {}: {pair:x?}", build.name);
            }
            assert_eq!(source.spans(), blocks, "build {}", build.name);
        }
    }

    #[test]
    fn a_guessed_place_is_laid_out_too() {
        // The table has one: where build 1086 keeps the worn pieces.
        let old = build("1086");
        let places = old
            .worn
            .expect("build 1086 has numbers for the worn places");
        assert!(places.iter().all(|place| place.grade == Grade::Guess));
        let mut world = World::new(old);
        world.worn[3] = Some(item(5));
        let source = world.source();
        let slot = world.record + u64::from(places[3].offset);
        assert_eq!(held(&source, slot, 8), world.worn_item(3));
        assert_eq!(held(&source, world.worn_item(3) + 0x08, 4), 70_005);
    }

    #[test]
    fn the_bag_starts_anywhere_in_its_list() {
        let newest = build("1108");
        let bag = newest.bag.expect("build 1108 has a bag");
        let mut world = World::new(newest);
        world.bag = vec![item(1), item(2), item(3)];
        world.bag_first = 7;
        let source = world.source();
        // Eight entries. The first item is led to by the last entry, the
        // next two by the first and the second: after the last entry comes
        // the first again.
        let entry = |index: u64| held(&source, world.bag_list() + 8 * index, 8);
        assert_eq!(entry(7), world.bag_place(0));
        assert_eq!(entry(0), world.bag_place(1));
        assert_eq!(entry(1), world.bag_place(2));
        for unused in 2..7 {
            assert_eq!(entry(unused), 0);
        }
        assert_eq!(source.read(world.bag_list() + 64, 1), None);
        let first = world.record + u64::from(bag.first.offset);
        assert_eq!(held(&source, first, 8), 7);
        // A start past the list's end counts on from the list's start.
        world.bag_first = 8 + 6;
        let source = world.source();
        let entry = |index: u64| held(&source, world.bag_list() + 8 * index, 8);
        assert_eq!(entry(6), world.bag_place(0));
        assert_eq!(entry(7), world.bag_place(1));
        assert_eq!(entry(0), world.bag_place(2));
        assert_eq!(held(&source, first, 8), 14);
    }

    #[test]
    fn a_list_has_room_for_every_item() {
        let mut world = World::new(build("1108"));
        for (items, entries) in [
            (0, 0),
            (1, 8),
            (8, 8),
            (9, 16),
            (16, 16),
            (17, 32),
            (40, 64),
            (64, 64),
            (65, 128),
        ] {
            world.bag = (0..items).map(item).collect();
            assert_eq!(world.bag_list_len(), entries, "{items} items");
        }
    }

    #[test]
    fn an_empty_bag_has_no_list() {
        let newest = build("1108");
        let bag = newest.bag.expect("build 1108 has a bag");
        let world = World::new(newest);
        let source = world.source();
        // Only the way to the record, the record itself, the map and the two
        // parts of the header.
        assert_eq!(world.blocks().len(), 6);
        for field in [bag.list, bag.list_len, bag.first, bag.count] {
            let at = world.record + u64::from(field.offset);
            assert_eq!(held(&source, at, 8), 0);
        }
    }

    #[test]
    fn a_name_is_cut_to_its_field() {
        let newest = build("1108");
        let field = newest.character.name;
        let at = |world: &World| world.record + u64::from(field.offset);
        let mut world = World::new(newest);
        // Longer than the 32 bytes of the field: the first 32 are laid,
        // and the byte after the field is not the name's.
        world.name = (b'a'..=b'z').chain(b'A'..=b'Z').collect();
        let source = world.source();
        assert_eq!(
            source.read(at(&world), 33),
            Some(b"abcdefghijklmnopqrstuvwxyzABCDEF\0".to_vec())
        );
        // Shorter: zero bytes fill the field. Any byte can be laid.
        world.name = vec![0xC3, 0x28, 0x07];
        let source = world.source();
        let mut said = vec![0xC3, 0x28, 0x07];
        said.resize(32, 0);
        assert_eq!(source.read(at(&world), 32), Some(said));
        world.name = vec![];
        assert_eq!(world.source().read(at(&world), 32), Some(vec![0; 32]));
    }

    #[test]
    fn a_number_is_cut_to_its_field() {
        let newest = build("1108");
        let mut world = World::new(newest);
        world.uid = u64::MAX;
        world.level = 0x1_0000_0005;
        world.silver = 0;
        let source = world.source();
        let field = |field: Field| held(&source, world.record + u64::from(field.offset), 4);
        assert_eq!(field(newest.character.uid), 0xFFFF_FFFF);
        assert_eq!(field(newest.character.level), 5);
        assert_eq!(field(newest.character.silver), 0);
        // The bytes right after the id are not the id's.
        let after = world.record + u64::from(newest.character.uid.offset) + 4;
        assert_eq!(held(&source, after, 4), 0);
    }

    #[test]
    fn a_world_can_be_moved() {
        let newest = build("1108");
        let start = 0x0000_0300_0000_0000;
        let mut world = World::new(newest).based_at(start);
        world.image_base = 0x7FF6_0000_0000;
        world.bag = vec![item(1)];
        world.worn[4] = Some(item(2));
        let source = world.source();
        assert_eq!(source.image_base(), 0x7FF6_0000_0000);
        let walked = walk(&source, newest).expect("a whole world");
        let Walked {
            numbers, bag, worn, ..
        } = walked;
        assert_eq!(numbers[0], 1_000_101);
        assert_eq!(bag, vec![70_001]);
        assert_eq!(worn, vec![0, 0, 0, 0, 70_002, 0, 0, 0]);
        // The root, the map and the header are in the image. All else lies
        // in one stretch from `start`.
        assert_eq!(world.root_slot(), 0x7FF6_0000_0000 + u64::from(newest.root));
        let spans = source.spans();
        assert!(spans.contains(&(world.root_slot(), 8)));
        let mut others = 0;
        for (addr, len) in spans {
            if !(0x7FF6_0000_0000..0x7FF6_1000_0000).contains(&addr) {
                assert!(addr >= start && addr + len as u64 <= start + 0x100_0000);
                others += 1;
            }
        }
        assert!(others >= 6, "the holder, the record, the bag and a piece");
        // A world that was not moved lies below that stretch.
        let other = World::new(newest);
        for (addr, len) in other.source().spans() {
            assert!(addr + len as u64 <= start, "{addr:#x}");
        }
    }

    #[test]
    fn two_worlds_fit_in_one_source() {
        let (newest, oldest) = (build("1108"), build("1083"));
        let first = World::new(newest).character(1_000_101, "Alpha", 120, 1);
        let second = World::new(oldest)
            .based_at(0x0000_0300_0000_0000)
            .character(1_000_202, "Bravo", 60, 2);
        let mut source = first.source();
        second.lay_into(&mut source);
        let walked = walk(&source, newest).expect("the first world");
        assert_eq!(walked.numbers, vec![1_000_101, 120, 1]);
        let walked = walk(&source, oldest).expect("the second world");
        assert_eq!(walked.numbers, vec![1_000_202, 60, 2]);
    }

    #[test]
    fn odd_builds_do_not_panic() {
        // Numbers no real build has: far places, huge and empty fields,
        // fields on top of each other, a bag without an item's record.
        let mut arbitrary = Arbitrary(0x9E37_79B9_7F4A_7C15);
        let mut laid = 0;
        for round in 0..400 {
            let mut odd = *build("1108");
            let mut wild = |field: &mut Field| {
                let roll = arbitrary.below(6);
                if roll == 0 {
                    field.offset = arbitrary.next() as u32;
                } else if roll == 1 {
                    field.offset = u32::MAX - arbitrary.below(64) as u32;
                }
                let roll = arbitrary.below(8);
                if roll == 0 {
                    field.size = arbitrary.next() as u32;
                } else if roll == 1 {
                    field.size = arbitrary.below(80) as u32;
                }
            };
            wild(&mut odd.character.uid);
            wild(&mut odd.character.name);
            wild(&mut odd.character.level);
            wild(&mut odd.character.silver);
            if let Some(bag) = odd.bag.as_mut() {
                wild(&mut bag.list);
                wild(&mut bag.list_len);
                wild(&mut bag.first);
                wild(&mut bag.count);
            }
            if let Some(item) = odd.item.as_mut() {
                wild(&mut item.uid);
                wild(&mut item.enchant);
                wild(&mut item.legendary);
            }
            if let Some(worn) = odd.worn.as_mut() {
                worn.iter_mut().for_each(&mut wild);
            }
            match round % 5 {
                0 => odd.item = None,
                1 => odd.self_ptrs = &[],
                2 => odd.self_ptrs = &[u32::MAX, 0, 4, u32::MAX - 3],
                _ => {}
            }
            odd.root = arbitrary.next() as u32;
            odd.tell = arbitrary.next() as u32;
            let mut world = World::new(&odd).based_at(arbitrary.next());
            world.image_base = arbitrary.next();
            world.bag = (0..arbitrary.below(5)).map(item).collect();
            world.bag_first = arbitrary.next();
            world.worn[round % 8] = Some(item(9));
            world.name = vec![b'x'; arbitrary.below(100) as usize];
            let blocks = world.blocks();
            let bytes: usize = blocks.iter().map(|(_, bytes)| bytes.len()).sum();
            assert!(bytes < 0x10_0000, "{bytes} bytes for one small world");
            laid += world.source().spans().len();
        }
        assert!(laid > 400 * 3);
    }
}
