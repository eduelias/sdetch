const PAGE: usize = 4096;

/// A buffer whose usable part starts on a page boundary, as direct I/O wants.
pub struct AlignedBuf {
    vec: Vec<u8>,
    start: usize,
    cap: usize,
}

impl AlignedBuf {
    pub fn new(cap: usize) -> AlignedBuf {
        let vec = vec![0u8; cap + PAGE];
        let start = vec.as_ptr().align_offset(PAGE);
        AlignedBuf { vec, start, cap }
    }

    pub fn slice(&self, len: usize) -> &[u8] {
        &self.vec[self.start..self.start + len.min(self.cap)]
    }

    pub fn slice_mut(&mut self, len: usize) -> &mut [u8] {
        &mut self.vec[self.start..self.start + len.min(self.cap)]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slices_are_page_aligned_and_sized() {
        let mut b = AlignedBuf::new(10_000);
        assert_eq!(b.slice(10_000).as_ptr() as usize % PAGE, 0);
        assert_eq!(b.slice_mut(5000).len(), 5000);
    }
}
