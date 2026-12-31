# CCOmem

CCO Memory Service: a small Windows program that reads your own characters' data from the running
Classic Conquer client, read-only, so that other tools can show it to you.

**Early work in progress.** Nothing here is ready to use yet.

- It only reads. It never writes to the game, never sends input, and does not hide itself.
- It is not made by, or connected with, the makers of the game. Whether the game's rules allow a
  program like this is for you to check before you use it.

## Building

Rust (stable) on Windows, with either toolchain:

    cargo test
    cargo build --release

## Licence

MIT, see [LICENSE](LICENSE).
