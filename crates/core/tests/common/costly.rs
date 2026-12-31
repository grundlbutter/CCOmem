//! Memory of a client that is made to cost as much time as it can.

/// The length of a receive buffer.
pub const SIZE: usize = 0x1_0000;

/// How far apart the false starts lie.
const APART: usize = 512;

/// A block of three times the buffer's length in which one address in 512
/// has all the numbers of a buffer around it. What lies between them reads as
/// overlapping frames that all lead to one point. Behind that point come a
/// few good frames, so that the search looks here, and then many that are no
/// messages, so that no chain is ever believed.
///
/// The bytes repeat after the length of the buffer. So each of the false
/// buffers holds the same ring, only turned.
pub fn costly_block() -> Vec<u8> {
    let bad = [8, 0, 0xE9, 3, 0xFF, 0xFF, 0xFF, 0xFF].repeat(100);
    let good = [12, 0, 0xE9, 3, 0x08, 1, 0x10, 1, 0x18, 1, 0x20, 1].repeat(10);
    let last = [good, bad].concat();
    let point = SIZE - last.len();
    let mut ring = [0x08, 0x08].repeat(SIZE / 2);
    ring[point..].copy_from_slice(&last);

    // A false start lies at every `start`. The numbers around it, and those
    // that belong to the start one length before it, take 32 bytes. They are
    // the inside of one field, so that a frame can go on across them.
    let starts: Vec<usize> = (APART..point - APART).step_by(APART).collect();
    let mut taken = vec![false; SIZE];
    for start in &starts {
        ring[start - 14..start - 12].copy_from_slice(&[0x0A, 32]);
        taken[start - 14..start + 20].fill(true);
    }
    // From the point backwards: each place gets the longest frame that ends
    // where another one starts. Its bytes are also one field of a payload.
    let mut leads = vec![false; SIZE + 1];
    leads[point] = true;
    for place in (0..point - 1000).rev().step_by(2) {
        let place = place & !1;
        if taken[place] || taken[place + 1] {
            continue;
        }
        let ends = |key: usize, high: usize| {
            let next = place + key + 256 * high;
            next <= point && leads[next]
        };
        let varints = (4..0x40)
            .rev()
            .flat_map(|high| (1..16).map(move |n| (8 * n, high)));
        // A field of four bytes: its key makes the odd lengths that are needed.
        let bytes = (!taken[place + 2..place + 6].contains(&true)).then_some((0x0A, 4));
        if let Some((key, high)) = varints.chain(bytes).find(|&(key, high)| ends(key, high)) {
            ring[place..place + 2].copy_from_slice(&[key as u8, high as u8]);
            leads[place] = true;
        }
    }

    let mut block = ring.repeat(3);
    for start in starts {
        let mut put = |at: usize, bytes: &[u8]| block[at..at + bytes.len()].copy_from_slice(bytes);
        put(start - 12, &0x120_u64.to_le_bytes());
        put(start - 4, &1_u32.to_le_bytes());
        put(start + 0x1_0004, &0_u64.to_le_bytes());
        put(start + 0x1_000C, &((SIZE - start) as u64).to_le_bytes());
    }
    block
}
