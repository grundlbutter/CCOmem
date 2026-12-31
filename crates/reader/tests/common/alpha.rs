//! A believable game client: Alpha, who carries silver and three items, wears two pieces and
//! gets messages. Whoever takes this in has `driver`, `lay` and `ring` beside it.

#![allow(dead_code)]

use super::driver::StandIn;
use super::lay::{lay, write};
use super::ring::{self, FakeRing};
use ccomem_core::builds::all;
use ccomem_core::source::testkit::{World, WorldItem};

/// The map whose warehouse Alpha uses.
pub const MAP: u64 = 1002;

/// A client that runs in a stand-in.
pub struct Playing {
    /// What its memory shows. Change it and call [`Playing::show`].
    pub world: World,
    /// Its receive buffer.
    pub ring: FakeRing,
}

impl Playing {
    /// Lays this client into a stand-in, with a receive buffer.
    pub fn start(game: &mut StandIn, world: World) -> Playing {
        let block = game.alloc(ring::BLOCK);
        let (ring, writes) = FakeRing::new(block);
        put(game, &writes);
        let world = lay(game, world);
        Playing { world, ring }
    }

    /// The memory now shows what `world` says.
    pub fn show(&self, game: &mut StandIn) {
        write(game, &self.world);
    }

    /// The server sends this message.
    pub fn hear(&mut self, game: &mut StandIn, (number, payload): (u16, Vec<u8>)) {
        put(game, &self.ring.push(number, &payload));
    }
}

fn put(game: &mut StandIn, writes: &[(u64, Vec<u8>)]) {
    for (address, bytes) in writes.iter().filter(|(_, bytes)| !bytes.is_empty()) {
        game.write(*address, bytes);
    }
}

/// An item of the bag, like many others.
pub fn item(uid: u64) -> WorldItem {
    WorldItem {
        uid,
        type_id: 1_088_000,
        dura: 1,
        max_dura: 1,
        ..WorldItem::default()
    }
}

/// Alpha in a client of the newest build that the program knows.
pub fn alpha() -> World {
    let mut world = World::new(&all()[0]).character(1_000_101, "Alpha", 120, 54_321);
    world.map_id = MAP;
    world.bag = [7_100_001, 7_100_002, 7_100_003].map(item).to_vec();
    // The right hand and the ring.
    world.worn[3] = Some(WorldItem {
        uid: 7_200_001,
        type_id: 410_339,
        plus: 5,
        dura: 4_200,
        max_dura: 7_000,
        socket1: 13,
        socket2: 255,
        enchant: 77,
        effect: 200,
        ..WorldItem::default()
    });
    world.worn[5] = Some(WorldItem {
        uid: 7_200_002,
        type_id: 150_199,
        dura: 3_000,
        max_dura: 3_100,
        ..WorldItem::default()
    });
    world
}
