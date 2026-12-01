use super::{Disk, Platform};
use crate::error::{Error, Result};
use std::fs::File;

/// Every method says disks are not supported here.
pub struct Unsupported;

fn no<T>() -> Result<T> {
    Err(Error::Unsupported("disks on this system"))
}

impl Platform for Unsupported {
    fn disks(&self) -> Result<Vec<Disk>> {
        no()
    }

    fn disk(&self, _id: &str) -> Result<Disk> {
        no()
    }

    fn unmount(&self, _d: &Disk) -> Result<()> {
        no()
    }

    fn open_rw(&self, _d: &Disk) -> Result<File> {
        no()
    }

    fn eject(&self, _d: &Disk) -> Result<()> {
        no()
    }
}
