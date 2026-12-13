//! Records the length and CRC-32 of the D2 code in a firmware image, so that
//! the firmware can check what it reads from QSPI flash.
//!
//! usage: seal-image <image.bin> <d2.bin>

use std::{env, fs, process::ExitCode};

use flate2::Crc;

/// The two words of `D2_SEAL` in `src/memory.rs` that come before the values.
const MARKER: [u32; 2] = [0x6D75_746E, 0x3264_6C73];

fn main() -> ExitCode {
    let mut arguments = env::args().skip(1);
    let (Some(image_path), Some(code_path)) = (arguments.next(), arguments.next()) else {
        eprintln!("usage: seal-image <image.bin> <d2.bin>");
        return ExitCode::FAILURE;
    };
    match seal(&image_path, &code_path) {
        Ok((length, crc)) => {
            println!("sealed {image_path}: D2 code {length} bytes, CRC-32 {crc:08x}");
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("seal-image: {error}");
            ExitCode::FAILURE
        }
    }
}

fn seal(image_path: &str, code_path: &str) -> Result<(u32, u32), String> {
    let mut image = fs::read(image_path).map_err(|error| format!("{image_path}: {error}"))?;
    let code = fs::read(code_path).map_err(|error| format!("{code_path}: {error}"))?;
    let marker: Vec<u8> = MARKER.iter().flat_map(|word| word.to_le_bytes()).collect();
    let mut found = image
        .windows(marker.len())
        .enumerate()
        .filter(|(_, window)| *window == marker)
        .map(|(offset, _)| offset + marker.len());
    let (Some(offset), None) = (found.next(), found.next()) else {
        return Err(format!("{image_path} does not hold exactly one seal"));
    };
    let length = u32::try_from(code.len()).map_err(|_| "D2 code too large".to_owned())?;
    let mut crc = Crc::new();
    crc.update(&code);
    let crc = crc.sum();
    let values = image
        .get_mut(offset..offset + 8)
        .ok_or_else(|| format!("{image_path} ends inside the seal"))?;
    values[..4].copy_from_slice(&length.to_le_bytes());
    values[4..].copy_from_slice(&crc.to_le_bytes());
    fs::write(image_path, image).map_err(|error| format!("{image_path}: {error}"))?;
    Ok((length, crc))
}
