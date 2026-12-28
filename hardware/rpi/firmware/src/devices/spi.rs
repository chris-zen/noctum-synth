//! Write-only access to a `/dev/spidevB.C` node.

use std::{
    fs::{self, File, OpenOptions},
    io::{self, Write},
    os::fd::AsRawFd,
    path::Path,
};

const SPI_IOC_MAGIC: u32 = 0x6B;
const DEFAULT_BUFFER_BYTES: usize = 4096;
const BUFFER_PARAMETER: &str = "/sys/module/spidev/parameters/bufsiz";

/// An open SPI device in mode 0, 8 bits per word.
pub struct SpiDevice {
    file: File,
    chunk_bytes: usize,
}

impl SpiDevice {
    pub fn open(path: &Path, hz: u32) -> io::Result<Self> {
        let file = OpenOptions::new()
            .write(true)
            .open(path)
            .map_err(|error| context(&format!("open {}", path.display()), error))?;
        let fd = file.as_raw_fd();
        set_u8(fd, 1, 0, "set SPI mode 0")?;
        set_u8(fd, 3, 8, "set 8 bits per word")?;
        set_u32(fd, 4, hz, "set SPI clock")?;
        Ok(Self {
            file,
            chunk_bytes: buffer_bytes(),
        })
    }

    /// Writes all of `bytes`, in pieces the driver accepts.
    pub fn write_all(&mut self, bytes: &[u8]) -> io::Result<()> {
        for chunk in bytes.chunks(self.chunk_bytes) {
            self.file
                .write_all(chunk)
                .map_err(|error| context("write to SPI", error))?;
        }
        Ok(())
    }
}

/// The spidev driver refuses writes longer than its `bufsiz` parameter.
fn buffer_bytes() -> usize {
    fs::read_to_string(BUFFER_PARAMETER)
        .ok()
        .and_then(|text| text.trim().parse().ok())
        .filter(|&bytes| bytes > 0)
        .unwrap_or(DEFAULT_BUFFER_BYTES)
}

fn set_u8(fd: i32, number: u32, value: u8, what: &str) -> io::Result<()> {
    let mut value = value;
    ioctl(fd, write_request(number, 1), &mut value, what)
}

fn set_u32(fd: i32, number: u32, value: u32, what: &str) -> io::Result<()> {
    let mut value = value;
    ioctl(fd, write_request(number, 4), &mut value, what)
}

/// `_IOW('k', number, size)` in the generic Linux encoding.
fn write_request(number: u32, size: u32) -> libc::c_ulong {
    libc::c_ulong::from((1 << 30) | (size << 16) | (SPI_IOC_MAGIC << 8) | number)
}

fn ioctl<T>(fd: i32, request: libc::c_ulong, argument: &mut T, what: &str) -> io::Result<()> {
    // SAFETY: `argument` is a live integer of the size the request encodes.
    let result = unsafe { libc::ioctl(fd, request as _, argument as *mut T) };
    if result < 0 {
        return Err(context(what, io::Error::last_os_error()));
    }
    Ok(())
}

fn context(what: &str, error: io::Error) -> io::Error {
    io::Error::new(error.kind(), format!("{what}: {error}"))
}

#[cfg(test)]
mod tests {
    use crate::devices::spi::write_request;

    #[test]
    fn ioctl_numbers_match_spidev_h() {
        assert_eq!(write_request(1, 1), 0x4001_6B01);
        assert_eq!(write_request(3, 1), 0x4001_6B03);
        assert_eq!(write_request(4, 4), 0x4004_6B04);
    }
}
