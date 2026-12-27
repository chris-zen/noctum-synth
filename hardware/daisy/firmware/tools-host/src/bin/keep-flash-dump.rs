//! Checks a copy of the QSPI flash that the debug probe read (`make
//! flash-dump`), and keeps it under its checksum: a later copy of a changed
//! flash gets another name, and none is ever written over.
//!
//! usage: keep-flash-dump <raw dump> <folder>

use std::{
    env,
    fs::{self, File},
    io::{ErrorKind, Write},
    path::{Path, PathBuf},
    process::ExitCode,
};

use flate2::Crc;

const FLASH_BYTES: usize = tools_micro::QSPI_SIZE_BYTES as usize;

fn main() -> ExitCode {
    let arguments: Vec<String> = env::args().skip(1).collect();
    let [raw, folder] = arguments.as_slice() else {
        eprintln!("usage: keep-flash-dump <raw dump> <folder>");
        return ExitCode::FAILURE;
    };
    match keep(Path::new(raw), Path::new(folder)) {
        Ok(path) => {
            println!("flash copied and checked: {}", path.display());
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("keep-flash-dump: {error}");
            ExitCode::FAILURE
        }
    }
}

fn keep(raw: &Path, folder: &Path) -> Result<PathBuf, String> {
    let raw_bytes = fs::read(raw).map_err(|error| format!("{}: {error}", raw.display()))?;
    let (flash, crc) = checked(&raw_bytes)?;
    let path = folder.join(format!("flash-{crc:08x}.bin"));
    let failed = |error| format!("{}: {error}", path.display());
    fs::create_dir_all(folder).map_err(failed)?;
    match File::create_new(&path) {
        Ok(mut file) => file.write_all(flash).map_err(failed)?,
        Err(error) if error.kind() == ErrorKind::AlreadyExists => {
            if fs::read(&path).map_err(failed)? != flash {
                return Err(format!("{} is there and is damaged", path.display()));
            }
        }
        Err(error) => return Err(failed(error)),
    }
    Ok(path)
}

/// The flash and its CRC-32, which the board has computed and put behind it.
fn checked(raw: &[u8]) -> Result<(&[u8], u32), String> {
    let Some((flash, &expected)) = raw.split_last_chunk::<4>() else {
        return Err("the dump is empty".into());
    };
    if flash.len() != FLASH_BYTES {
        return Err(format!("{} bytes and not {FLASH_BYTES}", flash.len()));
    }
    let expected = u32::from_le_bytes(expected);
    let mut crc = Crc::new();
    crc.update(flash);
    let found = crc.sum();
    if found != expected {
        return Err(format!(
            "the board read {expected:08x} and {found:08x} arrived: try again"
        ));
    }
    Ok((flash, found))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_whole_dump_with_the_boards_checksum_is_kept() {
        let good = raw(7);
        assert_eq!(checked(&good).unwrap().0, &good[..FLASH_BYTES]);
        assert!(checked(&good[..FLASH_BYTES]).is_err());
        assert!(checked(&good[4..]).is_err());
        assert!(checked(&[]).is_err());
        let mut damaged = good;
        damaged[FLASH_BYTES / 2] ^= 1;
        assert!(checked(&damaged).is_err());
    }

    #[test]
    fn a_later_dump_leaves_the_earlier_one() {
        let folder = env::temp_dir().join(format!("keep-flash-dump-{}", std::process::id()));
        let raw_path = folder.join("raw");
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(&folder).unwrap();
        let keep_flash_of = |fill| {
            fs::write(&raw_path, raw(fill)).unwrap();
            keep(&raw_path, &folder)
        };
        let first = keep_flash_of(1).unwrap();
        let second = keep_flash_of(2).unwrap();
        assert_ne!(first, second);
        assert_eq!(keep_flash_of(1).unwrap(), first);
        assert_eq!(fs::read(&first).unwrap(), [1; FLASH_BYTES]);

        fs::write(&first, [1; 8]).unwrap();
        assert!(keep_flash_of(1).is_err());
        assert_eq!(fs::read(&first).unwrap(), [1; 8]);
        fs::remove_dir_all(&folder).unwrap();
    }

    /// What the probe reads of a flash that is full of `fill`.
    fn raw(fill: u8) -> Vec<u8> {
        let mut bytes = vec![fill; FLASH_BYTES];
        let mut crc = Crc::new();
        crc.update(&bytes);
        bytes.extend(crc.sum().to_le_bytes());
        bytes
    }
}
