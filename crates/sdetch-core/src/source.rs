//! Where bytes come from: anything that can be read at an offset.

pub trait ReadAt {
    type Error;
    /// Fill `buf` from byte `off`. Short data is an error.
    fn read_exact_at(&self, buf: &mut [u8], off: u64) -> Result<(), Self::Error>;
}

#[derive(Debug, PartialEq, Eq)]
pub struct OutOfRange;

impl ReadAt for [u8] {
    type Error = OutOfRange;

    fn read_exact_at(&self, buf: &mut [u8], off: u64) -> Result<(), OutOfRange> {
        let start = usize::try_from(off).map_err(|_| OutOfRange)?;
        let end = start.checked_add(buf.len()).ok_or(OutOfRange)?;
        let src = self.get(start..end).ok_or(OutOfRange)?;
        buf.copy_from_slice(src);
        Ok(())
    }
}
