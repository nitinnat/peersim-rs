//! `java.util.HashMap`, `HashSet` and `Hashtable` with the iteration order and `toString`
//! output of JDK 21, for the places where PeerSim's output or behaviour follows that order.
//!
//! Each type is a direct port of the JDK's table layout: bucket index, chain order, resize
//! and rehash, and for `HashMap` the red-black tree bins that replace long chains, because
//! a tree bin lists its entries in a different order than the chain it replaced.
//! They are written for exactness, not speed.
//!
//! `Display` gives `toString`. It uses the `Display` of keys and values, which equals Java's
//! `toString` for integers, booleans and strings; wrap floats in a type that formats them
//! with `peersim-javafmt`.

mod hash;
mod hashmap;
mod hashtable;

pub use hash::JavaHash;
pub use hashmap::{JavaHashMap, JavaHashSet};
pub use hashtable::JavaHashtable;
