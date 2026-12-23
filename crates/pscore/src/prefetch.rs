//! The only `unsafe` code for prefetching. A prefetch is a hint: it reads and writes nothing
//! that the program can see, and an invalid address has no effect.

/// Starts loading `values[index]` into the cache. Does nothing past the end, or on processors
/// other than ARM64 and x86-64. For [`Protocol::prefetch`](crate::Protocol::prefetch).
#[inline]
pub fn prefetch<T>(values: &[T], index: usize) {
    if let Some(value) = values.get(index) {
        prefetch_ref(value);
    }
}

#[inline(always)]
pub(crate) fn prefetch_ref<T: ?Sized>(value: &T) {
    let _address: *const u8 = std::ptr::from_ref(value).cast();
    // SAFETY: neither instruction can fault or change memory, registers or flags.
    #[cfg(all(target_arch = "aarch64", not(miri)))]
    unsafe {
        std::arch::asm!(
            "prfm pldl1keep, [{}]",
            in(reg) _address,
            options(nostack, preserves_flags, readonly)
        );
    }
    // SAFETY: as above, and every x86-64 processor has SSE.
    #[cfg(target_arch = "x86_64")]
    unsafe {
        use std::arch::x86_64::{_mm_prefetch, _MM_HINT_T0};
        _mm_prefetch::<_MM_HINT_T0>(_address.cast());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn any_index_and_size_is_allowed() {
        let values = [1u8, 2, 3];
        for index in [0, 2, 3, usize::MAX] {
            prefetch(&values, index);
        }
        prefetch(&[(); 2], 1);
        prefetch::<u64>(&[], 0);
        prefetch_ref::<dyn std::fmt::Debug>(&());
        assert_eq!(values, [1, 2, 3]);
    }
}
