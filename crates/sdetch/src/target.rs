use std::fs::File;
use std::os::unix::fs::FileExt;

pub trait Target: Sync {
    fn write_all_at(&self, buf: &[u8], off: u64) -> std::io::Result<()>;
    fn read_exact_at(&self, buf: &mut [u8], off: u64) -> std::io::Result<()>;
    fn sync(&self) -> std::io::Result<()>;
}

impl Target for File {
    fn write_all_at(&self, buf: &[u8], off: u64) -> std::io::Result<()> {
        FileExt::write_all_at(self, buf, off)
    }

    fn read_exact_at(&self, buf: &mut [u8], off: u64) -> std::io::Result<()> {
        FileExt::read_exact_at(self, buf, off)
    }

    fn sync(&self) -> std::io::Result<()> {
        self.sync_all()
    }
}
