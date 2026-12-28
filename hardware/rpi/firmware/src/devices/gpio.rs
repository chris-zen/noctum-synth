//! Output and input lines through the GPIO character device (uAPI v2), with no
//! crates.

use std::{
    fs::{self, File},
    io,
    os::fd::{AsRawFd, FromRawFd, OwnedFd},
    path::{Path, PathBuf},
};

const GPIO_MAGIC: u32 = 0xB4;
const GET_CHIPINFO_NR: u32 = 0x01;
const GET_LINE_NR: u32 = 0x07;
const GET_VALUES_NR: u32 = 0x0E;
const SET_VALUES_NR: u32 = 0x0F;

const FLAG_INPUT: u64 = 1 << 2;
const FLAG_OUTPUT: u64 = 1 << 3;
const FLAG_BIAS_PULL_UP: u64 = 1 << 8;
const ATTR_ID_OUTPUT_VALUES: u32 = 2;
const MAX_LINES: usize = 64;
const MAX_ATTRS: usize = 10;
const LABEL_LEN: usize = 32;

/// How the lines show up in `gpioinfo`.
const CONSUMER: &str = "noctum";

/// The Allwinner H616/H618 main pin controller (ports PA to PI).
const H618_PIO_LABEL: &str = "300b000";

/// Two output lines requested together: `a` is bit 0 and `b` is bit 1.
pub struct OutputPair {
    fd: OwnedFd,
    pub chip: PathBuf,
}

impl OutputPair {
    /// Requests both lines as outputs at the given initial levels. The chip is
    /// `chip`, or else the H618 pin controller.
    pub fn open(
        chip: Option<&Path>,
        a: u32,
        a_high: bool,
        b: u32,
        b_high: bool,
    ) -> io::Result<Self> {
        let chip_path = match chip {
            Some(path) => path.to_path_buf(),
            None => find_pin_controller(a.max(b))?,
        };
        let chip_file = File::open(&chip_path)
            .map_err(|error| context(&format!("open {}", chip_path.display()), error))?;

        let mut request = LineRequest::zeroed();
        request.offsets[0] = a;
        request.offsets[1] = b;
        request.num_lines = 2;
        copy_label(&mut request.consumer, CONSUMER);
        request.config.flags = FLAG_OUTPUT;
        request.config.num_attrs = 1;
        request.config.attrs[0].attr.id = ATTR_ID_OUTPUT_VALUES;
        request.config.attrs[0].attr.value = u64::from(a_high) | (u64::from(b_high) << 1);
        request.config.attrs[0].mask = 0b11;

        ioctl(
            chip_file.as_raw_fd(),
            get_line_request(),
            &mut request,
            "request GPIO lines (already in use by a driver?)",
        )?;
        // SAFETY: the kernel returned a new descriptor for the line request.
        let fd = unsafe { OwnedFd::from_raw_fd(request.fd) };
        Ok(Self {
            fd,
            chip: chip_path,
        })
    }

    pub fn set_a(&self, high: bool) -> io::Result<()> {
        self.set(0b01, u64::from(high))
    }

    pub fn set_b(&self, high: bool) -> io::Result<()> {
        self.set(0b10, u64::from(high) << 1)
    }

    fn set(&self, mask: u64, bits: u64) -> io::Result<()> {
        let mut values = LineValues { bits, mask };
        ioctl(
            self.fd.as_raw_fd(),
            set_values_request(),
            &mut values,
            "set GPIO values",
        )
    }
}

/// Input lines read together: line `n` of the request is bit `n` of a reading.
pub struct InputLines {
    fd: OwnedFd,
    /// The pull-ups are on. Otherwise the lines float unless the board pulls
    /// them up.
    pub pulled_up: bool,
}

impl InputLines {
    /// Requests `offsets` (at most 64) as inputs with pull-ups. If the pin
    /// controller refuses the bias, asks again without it and says so in
    /// [`InputLines::pulled_up`].
    pub fn open(chip: Option<&Path>, offsets: &[u32]) -> io::Result<Self> {
        if offsets.is_empty() || offsets.len() > MAX_LINES {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("{} input lines, expected 1 to {MAX_LINES}", offsets.len()),
            ));
        }
        let highest = offsets.iter().copied().max().unwrap_or(0);
        let chip_path = match chip {
            Some(path) => path.to_path_buf(),
            None => find_pin_controller(highest)?,
        };
        let chip_file = File::open(&chip_path)
            .map_err(|error| context(&format!("open {}", chip_path.display()), error))?;
        let request = |flags| {
            let mut request = LineRequest::zeroed();
            request.offsets[..offsets.len()].copy_from_slice(offsets);
            request.num_lines = offsets.len() as u32;
            copy_label(&mut request.consumer, CONSUMER);
            request.config.flags = flags;
            ioctl(
                chip_file.as_raw_fd(),
                get_line_request(),
                &mut request,
                "request GPIO input lines (already in use by a driver?)",
            )
            .map(|()| request.fd)
        };
        let (fd, pulled_up) = match request(FLAG_INPUT | FLAG_BIAS_PULL_UP) {
            Ok(fd) => (fd, true),
            Err(_) => (request(FLAG_INPUT)?, false),
        };
        // SAFETY: the kernel returned a new descriptor for the line request.
        let fd = unsafe { OwnedFd::from_raw_fd(fd) };
        Ok(Self { fd, pulled_up })
    }

    /// The level of every line, `true` for high, in the order of the request.
    pub fn read(&self, lines: usize) -> io::Result<u64> {
        let mut values = LineValues {
            bits: 0,
            mask: mask(lines),
        };
        ioctl(
            self.fd.as_raw_fd(),
            get_values_request(),
            &mut values,
            "read GPIO values",
        )?;
        Ok(values.bits)
    }
}

fn mask(lines: usize) -> u64 {
    if lines >= 64 {
        u64::MAX
    } else {
        (1 << lines) - 1
    }
}

/// Parses `PH4` into the pin controller's line offset (port letter times 32,
/// plus the pin) or a plain number.
pub fn parse_line(text: &str) -> Result<u32, String> {
    if let Ok(number) = text.parse::<u32>() {
        return Ok(number);
    }
    let upper = text.to_ascii_uppercase();
    let rest = upper
        .strip_prefix('P')
        .ok_or_else(|| format!("{text}: expected a line number or a name like PH4"))?;
    let mut chars = rest.chars();
    let port = chars
        .next()
        .filter(|letter| ('A'..='I').contains(letter))
        .ok_or_else(|| format!("{text}: port letter must be A to I"))?;
    let pin: u32 = chars
        .as_str()
        .parse()
        .map_err(|_| format!("{text}: expected a pin number after the port letter"))?;
    if pin >= 32 {
        return Err(format!("{text}: pin must be below 32"));
    }
    Ok((u32::from(port) - u32::from('A')) * 32 + pin)
}

fn find_pin_controller(highest_offset: u32) -> io::Result<PathBuf> {
    let mut seen = Vec::new();
    let mut fallback = None;
    let mut entries: Vec<_> = fs::read_dir("/dev")?
        .filter_map(Result::ok)
        .filter(|entry| entry.file_name().to_string_lossy().starts_with("gpiochip"))
        .map(|entry| entry.path())
        .collect();
    entries.sort();
    for path in entries {
        let Ok(file) = File::open(&path) else {
            continue;
        };
        let mut info = ChipInfo::zeroed();
        if ioctl(
            file.as_raw_fd(),
            chipinfo_request(),
            &mut info,
            "read GPIO chip info",
        )
        .is_err()
        {
            continue;
        }
        let label = label_text(&info.label);
        seen.push(format!("{} {label} ({} lines)", path.display(), info.lines));
        if label.contains(H618_PIO_LABEL) {
            return Ok(path);
        }
        if info.lines > highest_offset && fallback.is_none() {
            fallback = Some(path);
        }
    }
    fallback.ok_or_else(|| {
        io::Error::other(format!(
            "no GPIO chip with the H618 pin controller; found: {}",
            seen.join(", ")
        ))
    })
}

#[repr(C)]
struct ChipInfo {
    name: [u8; LABEL_LEN],
    label: [u8; LABEL_LEN],
    lines: u32,
}

impl ChipInfo {
    fn zeroed() -> Self {
        Self {
            name: [0; LABEL_LEN],
            label: [0; LABEL_LEN],
            lines: 0,
        }
    }
}

#[repr(C)]
struct LineAttribute {
    id: u32,
    padding: u32,
    value: u64,
}

#[repr(C)]
struct LineConfigAttribute {
    attr: LineAttribute,
    mask: u64,
}

#[repr(C)]
struct LineConfig {
    flags: u64,
    num_attrs: u32,
    padding: [u32; 5],
    attrs: [LineConfigAttribute; MAX_ATTRS],
}

#[repr(C)]
struct LineRequest {
    offsets: [u32; MAX_LINES],
    consumer: [u8; LABEL_LEN],
    config: LineConfig,
    num_lines: u32,
    event_buffer_size: u32,
    padding: [u32; 5],
    fd: i32,
}

impl LineRequest {
    fn zeroed() -> Self {
        // SAFETY: every field is an integer or an array of integers.
        unsafe { std::mem::zeroed() }
    }
}

#[repr(C)]
struct LineValues {
    bits: u64,
    mask: u64,
}

fn chipinfo_request() -> libc::c_ulong {
    ioc(IOC_READ, GET_CHIPINFO_NR, size_of::<ChipInfo>())
}

fn get_line_request() -> libc::c_ulong {
    ioc(IOC_READ | IOC_WRITE, GET_LINE_NR, size_of::<LineRequest>())
}

fn get_values_request() -> libc::c_ulong {
    ioc(IOC_READ | IOC_WRITE, GET_VALUES_NR, size_of::<LineValues>())
}

fn set_values_request() -> libc::c_ulong {
    ioc(IOC_READ | IOC_WRITE, SET_VALUES_NR, size_of::<LineValues>())
}

const IOC_WRITE: u32 = 1;
const IOC_READ: u32 = 2;

/// The generic Linux ioctl encoding used by arm64 and x86.
fn ioc(direction: u32, number: u32, size: usize) -> libc::c_ulong {
    let size = size as u32;
    libc::c_ulong::from((direction << 30) | (size << 16) | (GPIO_MAGIC << 8) | number)
}

fn ioctl<T>(fd: i32, request: libc::c_ulong, argument: &mut T, what: &str) -> io::Result<()> {
    // SAFETY: `argument` is a live repr(C) struct of the size the request encodes.
    let result = unsafe { libc::ioctl(fd, request as _, argument as *mut T) };
    if result < 0 {
        return Err(context(what, io::Error::last_os_error()));
    }
    Ok(())
}

fn context(what: &str, error: io::Error) -> io::Error {
    io::Error::new(error.kind(), format!("{what}: {error}"))
}

fn copy_label(target: &mut [u8; LABEL_LEN], text: &str) {
    let bytes = text.as_bytes();
    let len = bytes.len().min(LABEL_LEN - 1);
    target[..len].copy_from_slice(&bytes[..len]);
}

fn label_text(label: &[u8; LABEL_LEN]) -> String {
    let end = label
        .iter()
        .position(|&byte| byte == 0)
        .unwrap_or(LABEL_LEN);
    String::from_utf8_lossy(&label[..end]).into_owned()
}

#[cfg(test)]
mod tests {
    use crate::devices::gpio::{
        ChipInfo, LineRequest, LineValues, chipinfo_request, get_line_request, get_values_request,
        mask, parse_line, set_values_request,
    };

    #[test]
    fn structs_match_the_kernel_abi() {
        assert_eq!(size_of::<ChipInfo>(), 68);
        assert_eq!(size_of::<LineRequest>(), 592);
        assert_eq!(size_of::<LineValues>(), 16);
    }

    #[test]
    fn ioctl_numbers_match_linux_gpio_h() {
        assert_eq!(chipinfo_request(), 0x8044_B401);
        assert_eq!(get_line_request(), 0xC250_B407);
        assert_eq!(get_values_request(), 0xC010_B40E);
        assert_eq!(set_values_request(), 0xC010_B40F);
    }

    #[test]
    fn masks_cover_the_requested_lines() {
        assert_eq!(mask(15), 0x7FFF);
        assert_eq!(mask(64), u64::MAX);
    }

    #[test]
    fn parses_pin_names_and_numbers() {
        assert_eq!(parse_line("PH4"), Ok(228));
        assert_eq!(parse_line("pi6"), Ok(262));
        assert_eq!(parse_line("PA0"), Ok(0));
        assert_eq!(parse_line("42"), Ok(42));
    }

    #[test]
    fn rejects_bad_pin_names() {
        assert!(parse_line("PZ1").is_err());
        assert!(parse_line("PH40").is_err());
        assert!(parse_line("H4").is_err());
    }
}
