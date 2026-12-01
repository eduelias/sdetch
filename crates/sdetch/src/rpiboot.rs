//! Boot a Raspberry Pi Compute Module in USB boot mode into the Raspberry Pi mass-storage
//! firmware, so its eMMC appears on the host as a USB disk.
//!
//! This is the protocol of `rpiboot` (raspberrypi/usbboot, Apache-2.0), ported to `nusb`:
//!
//! 1. The boot ROM enumerates as 0a5c:2763/2764 with serial-number string index 0 (or 3).
//!    We send a boot message (bootcode length + 20-byte signature) and `bootcode.bin`.
//! 2. `bootcode.bin` re-enumerates with another serial index and asks for files by name
//!    (GetFileSize / ReadFile / Done). We serve `start.elf` from the `msd/` firmware.
//! 3. `start.elf` exposes the eMMC as USB mass storage.
//!
//! Every transfer starts with a vendor control request whose value/index carry the length;
//! data then follows on the bulk OUT endpoint, or comes back in the control IN data stage.
//!
//! The functions print nothing: progress goes to the `log` callback.

use crate::error::{Error, Result};
use nusb::MaybeFuture;
use nusb::transfer::{
    Buffer, Bulk, ControlIn, ControlOut, ControlType, Out, Recipient, TransferError,
};
use std::time::{Duration, Instant};

const BOOTCODE: &[u8] = include_bytes!("../firmware/msd/bootcode.bin");
const START_ELF: &[u8] = include_bytes!("../firmware/msd/start.elf");

const VENDOR: u16 = 0x0a5c;
const PRODUCTS: [u16; 2] = [0x2763, 0x2764];
const MAX_BULK: usize = 16 * 1024;

fn usb(text: impl Into<String>) -> Error {
    Error::Usb(text.into())
}

fn firmware_file(name: &str) -> Option<&'static [u8]> {
    match name.rsplit('/').next().unwrap_or(name) {
        "bootcode.bin" => Some(BOOTCODE),
        "start.elf" => Some(START_ELF),
        _ => None,
    }
}

fn find_device() -> Result<Option<nusb::DeviceInfo>> {
    Ok(nusb::list_devices()
        .wait()
        .map_err(|e| usb(format!("listing USB devices: {e}")))?
        .find(|d| d.vendor_id() == VENDOR && PRODUCTS.contains(&d.product_id())))
}

/// Is a device in USB boot mode attached?
pub fn find() -> Result<bool> {
    Ok(find_device()?.is_some())
}

struct Conn {
    dev: nusb::Device,
    out: nusb::Endpoint<Bulk, Out>,
    _intf: nusb::Interface,
}

impl Conn {
    fn open(info: &nusb::DeviceInfo) -> Result<(Conn, u8)> {
        let dev = info
            .open()
            .wait()
            .map_err(|e| usb(format!("opening the boot device: {e}")))?;
        let serial_index = dev
            .device_descriptor()
            .serial_number_string_index()
            .map(|n| n.get())
            .unwrap_or(0);
        // Some boards come up with two interfaces: mass storage first, then the vendor one.
        let n_intf = dev
            .active_configuration()
            .map(|c| c.interfaces().count())
            .unwrap_or(1);
        let (intf_no, ep) = if n_intf <= 1 {
            (0u8, 0x01u8)
        } else {
            (1u8, 0x03u8)
        };
        let intf = dev.claim_interface(intf_no).wait().map_err(|e| {
            usb(format!(
                "claiming interface {intf_no} of the boot device: {e}"
            ))
        })?;
        let out = intf
            .endpoint::<Bulk, Out>(ep)
            .map_err(|e| usb(format!("opening bulk endpoint 0x{ep:02x}: {e}")))?;
        Ok((
            Conn {
                dev,
                out,
                _intf: intf,
            },
            serial_index,
        ))
    }

    fn ep_write(&mut self, data: &[u8]) -> std::result::Result<(), TransferError> {
        let len = data.len();
        self.dev
            .control_out(
                ControlOut {
                    control_type: ControlType::Vendor,
                    recipient: Recipient::Device,
                    request: 0,
                    value: (len & 0xffff) as u16,
                    index: (len >> 16) as u16,
                    data: &[],
                },
                Duration::from_secs(1),
            )
            .wait()?;
        for chunk in data.chunks(MAX_BULK) {
            let c = self
                .out
                .transfer_blocking(Buffer::from(chunk.to_vec()), Duration::from_secs(5));
            c.status?;
            if c.actual_len != chunk.len() {
                return Err(TransferError::Unknown(0));
            }
        }
        Ok(())
    }

    fn ep_read(
        &self,
        len: usize,
        timeout: Duration,
    ) -> std::result::Result<Vec<u8>, TransferError> {
        self.dev
            .control_in(
                ControlIn {
                    control_type: ControlType::Vendor,
                    recipient: Recipient::Device,
                    request: 0,
                    value: (len & 0xffff) as u16,
                    index: (len >> 16) as u16,
                    length: len as u16,
                },
                timeout,
            )
            .wait()
    }

    /// Stage 1: hand `bootcode.bin` to the boot ROM.
    fn second_stage(&mut self) -> Result<()> {
        let mut msg = [0u8; 24];
        msg[..4].copy_from_slice(&(BOOTCODE.len() as i32).to_le_bytes());
        self.ep_write(&msg)
            .map_err(|e| usb(format!("sending the boot message: {e}")))?;
        self.ep_write(BOOTCODE)
            .map_err(|e| usb(format!("sending bootcode.bin: {e}")))?;
        std::thread::sleep(Duration::from_secs(1));
        match self.ep_read(4, Duration::from_secs(2)) {
            Ok(r) if r.len() == 4 => {
                let code = i32::from_le_bytes(r[..4].try_into().unwrap());
                if code != 0 {
                    return Err(usb(format!(
                        "the boot ROM rejected bootcode.bin (0x{code:x})"
                    )));
                }
                Ok(())
            }
            // The ROM may drop off the bus before answering; it then re-enumerates.
            Ok(_) | Err(TransferError::Disconnected) | Err(_) => Ok(()),
        }
    }

    /// Stage 2: serve the files `bootcode.bin` asks for until it says it is done.
    fn file_server(&mut self, log: &dyn Fn(&str)) -> Result<()> {
        let mut current: Option<&'static [u8]> = None;
        loop {
            let m = match self.ep_read(260, Duration::from_secs(20)) {
                Ok(m) => m,
                Err(TransferError::Disconnected) => return Ok(()),
                Err(e) => {
                    log(&format!("file server: {e}, retrying"));
                    std::thread::sleep(Duration::from_secs(1));
                    continue;
                }
            };
            if m.len() != 260 {
                return Err(usb(format!(
                    "incomplete file server message ({} bytes)",
                    m.len()
                )));
            }
            let command = i32::from_le_bytes(m[..4].try_into().unwrap());
            let name_bytes = &m[4..];
            let end = name_bytes
                .iter()
                .position(|b| *b == 0)
                .unwrap_or(name_bytes.len());
            let name = String::from_utf8_lossy(&name_bytes[..end]).to_string();
            if name.is_empty() {
                let _ = self.ep_write(&[]);
                return Ok(());
            }
            if name.starts_with('*') && command != 2 {
                let _ = self.ep_write(&[]);
                continue;
            }
            match command {
                0 => {
                    current = if name.contains("..") {
                        None
                    } else {
                        firmware_file(&name)
                    };
                    match current {
                        Some(f) => {
                            self.dev
                                .control_out(
                                    ControlOut {
                                        control_type: ControlType::Vendor,
                                        recipient: Recipient::Device,
                                        request: 0,
                                        value: (f.len() & 0xffff) as u16,
                                        index: (f.len() >> 16) as u16,
                                        data: &[],
                                    },
                                    Duration::from_secs(1),
                                )
                                .wait()
                                .map_err(|e| usb(format!("answering the size of {name}: {e}")))?;
                        }
                        None => {
                            let _ = self.ep_write(&[]);
                        }
                    }
                }
                1 => match current.take() {
                    Some(f) => {
                        log(&format!("sending {name} ({} bytes)", f.len()));
                        self.ep_write(f)
                            .map_err(|e| usb(format!("sending {name}: {e}")))?;
                    }
                    None => {
                        let _ = self.ep_write(&[]);
                    }
                },
                2 => return Ok(()),
                c => return Err(usb(format!("unknown file server command {c}"))),
            }
        }
    }
}

/// Wait up to `wait` for a board in USB boot mode, then boot it into mass-storage mode.
/// Returns false if no board showed up in time.
pub fn boot_to_mass_storage(wait: Option<Duration>, log: &dyn Fn(&str)) -> Result<bool> {
    let start = Instant::now();
    let mut last_hint = Instant::now() - Duration::from_secs(3600);
    let mut stage_done = false;
    loop {
        let Some(info) = find_device()? else {
            if stage_done {
                // bootcode/start.elf finished and the boot device is gone: done.
                return Ok(true);
            }
            if let Some(w) = wait {
                if start.elapsed() > w {
                    return Ok(false);
                }
            }
            if last_hint.elapsed() > Duration::from_secs(60) {
                log(
                    "waiting for a board in USB boot mode (boot-disable jumper fitted, USB to this computer, power on)",
                );
                last_hint = Instant::now();
            }
            std::thread::sleep(Duration::from_millis(300));
            continue;
        };
        std::thread::sleep(Duration::from_secs(1));
        let (mut conn, serial_index) = match Conn::open(&info) {
            Ok(c) => c,
            Err(e) => {
                log(&format!("{e}; retrying"));
                std::thread::sleep(Duration::from_secs(1));
                continue;
            }
        };
        if serial_index == 0 || serial_index == 3 {
            log("boot ROM found, sending bootcode.bin");
            conn.second_stage()?;
        } else {
            log("bootcode.bin is running, serving the mass-storage firmware");
            conn.file_server(log)?;
            stage_done = true;
        }
        drop(conn);
        std::thread::sleep(Duration::from_secs(1));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn firmware_lookup() {
        assert_eq!(
            firmware_file("bootcode.bin").map(<[u8]>::len),
            Some(BOOTCODE.len())
        );
        assert_eq!(
            firmware_file("start.elf").map(<[u8]>::len),
            Some(START_ELF.len())
        );
        assert_eq!(
            firmware_file("msd/start.elf").map(<[u8]>::len),
            Some(START_ELF.len())
        );
        assert_eq!(
            firmware_file("a/b/bootcode.bin").map(<[u8]>::len),
            Some(BOOTCODE.len())
        );
        assert!(firmware_file("fixup.dat").is_none());
        assert!(firmware_file("").is_none());
    }
}
