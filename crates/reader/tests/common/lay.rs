//! Laying a made-up game client into a stand-in. Whoever takes this in has `driver` beside it.

use super::driver::StandIn;
use ccomem_core::source::testkit::World;

/// Lays a made-up game client into a stand-in: what a game keeps in its program image as far
/// from the stand-in's own image, and all the rest in a block of 1 MiB. Gives back the client
/// as it lies there. Change it and lay its blocks again to let the game go on.
pub fn lay(game: &mut StandIn, world: World) -> World {
    let build = world.build;
    let offsets = [build.root, build.map.object];
    let first = u64::from(offsets[0].min(offsets[1])) & !0xFFFF;
    let last = u64::from(offsets[0].max(offsets[1])) + 0x1000;
    game.place(first, (last - first) as usize);
    let mut world = world.based_at(game.alloc(1 << 20));
    world.image_base = game.image();
    // The stand-in is another program, so it has a header of its own.
    world.image = None;
    write(game, &world);
    world
}

/// Writes every block of a made-up client that lies in a stand-in already.
pub fn write(game: &mut StandIn, world: &World) {
    for (address, bytes) in world.blocks() {
        game.write(address, &bytes);
    }
}
