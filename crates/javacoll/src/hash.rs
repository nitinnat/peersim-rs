use std::cmp::Ordering;

/// What the Java collections need from a key type.
pub trait JavaHash: Eq {
    /// `Object.hashCode()`.
    fn java_hash(&self) -> i32;

    /// `Comparable.compareTo`. `HashMap` orders keys with equal hashes by it inside a tree
    /// bin. A Java key class that is not `Comparable` falls back to
    /// `System.identityHashCode` there, which no port can reproduce.
    fn java_cmp(&self, other: &Self) -> Ordering;
}

/// `Integer`.
impl JavaHash for i32 {
    fn java_hash(&self) -> i32 {
        *self
    }

    fn java_cmp(&self, other: &Self) -> Ordering {
        self.cmp(other)
    }
}

/// `Long`.
impl JavaHash for i64 {
    fn java_hash(&self) -> i32 {
        (*self ^ (*self as u64 >> 32) as i64) as i32
    }

    fn java_cmp(&self, other: &Self) -> Ordering {
        self.cmp(other)
    }
}

/// `String`: both the hash and the order are over UTF-16 code units, so the order differs
/// from Rust's for strings with characters outside the Basic Multilingual Plane.
impl JavaHash for str {
    fn java_hash(&self) -> i32 {
        self.encode_utf16().fold(0, |h, c| h.wrapping_mul(31).wrapping_add(i32::from(c)))
    }

    fn java_cmp(&self, other: &Self) -> Ordering {
        self.encode_utf16().cmp(other.encode_utf16())
    }
}

impl JavaHash for String {
    fn java_hash(&self) -> i32 {
        self.as_str().java_hash()
    }

    fn java_cmp(&self, other: &Self) -> Ordering {
        self.as_str().java_cmp(other)
    }
}

impl<T: JavaHash + ?Sized> JavaHash for &T {
    fn java_hash(&self) -> i32 {
        (**self).java_hash()
    }

    fn java_cmp(&self, other: &Self) -> Ordering {
        (**self).java_cmp(other)
    }
}
