use std::io;

#[derive(std::fmt::Debug)]
pub enum Error {
    InvalidHeader(&'static str),
    /// The archive is fine, but another key made it.
    WrongKey,
    IO(io::Error),
    InvalidBlock(&'static str),
    /// The block chain revisited an offset, or ran past the block cap. A
    /// hostile or corrupt archive can point a block's `next_chain` back at
    /// itself; without this the reader recurses until the stack dies.
    ChainLoop(u64),
    /// The directory tree nested deeper than [`crate::pk2::constants::MAX_DIR_DEPTH`].
    /// The block cap cannot catch this: it counts blocks, and every level is a
    /// *new stack frame*, so a chain of unique offsets overflows the stack
    /// long before the count is reached.
    DirectoryTooDeep(u64),
    /// The tree named more directories than the archive has blocks. Every
    /// directory lists its entries in a block of its own, so only a corrupt
    /// or hostile archive gets here.
    TooManyDirectories(u64),
}
