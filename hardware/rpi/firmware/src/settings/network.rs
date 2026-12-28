//! What the network pages show: the board's address and the QR code that joins
//! a phone to the Wi-Fi setup hotspot.

use std::{
    ffi::CStr,
    net::Ipv4Addr,
    process::{Command, Stdio},
};

use noctum_hesper_panel::ui::settings::QR_MAX_SIZE;
use qrcodegen::{QrCode, QrCodeEcc};

/// The program of the Orange Pi images that prints the hotspot's credentials.
const SETUP_CODE_COMMAND: &str = "/usr/bin/noctum-wifi-setup-code";
/// The program of the same images that forgets the network.
const DISCONNECT_COMMAND: &str = "/usr/bin/noctum-wifi-disconnect";

/// An interface with an IPv4 address.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Address {
    pub interface: String,
    pub ip: Ipv4Addr,
}

/// The addresses of the interfaces that are up, other than the loopback, with
/// the Wi-Fi and Ethernet ahead of the USB gadget and the rest.
pub fn addresses() -> Vec<Address> {
    let mut found = Vec::new();
    let mut list: *mut libc::ifaddrs = std::ptr::null_mut();
    // SAFETY: `list` is filled in by the call and freed once below; the entries
    // are only read while it is alive.
    unsafe {
        if libc::getifaddrs(&mut list) != 0 {
            return found;
        }
        let mut entry = list;
        while !entry.is_null() {
            let item = &*entry;
            entry = item.ifa_next;
            let up = item.ifa_flags & libc::IFF_UP as libc::c_uint != 0;
            let loopback = item.ifa_flags & libc::IFF_LOOPBACK as libc::c_uint != 0;
            if !up || loopback || item.ifa_addr.is_null() {
                continue;
            }
            if i32::from((*item.ifa_addr).sa_family) != libc::AF_INET {
                continue;
            }
            let socket = &*(item.ifa_addr as *const libc::sockaddr_in);
            found.push(Address {
                interface: CStr::from_ptr(item.ifa_name).to_string_lossy().into_owned(),
                ip: Ipv4Addr::from(u32::from_be(socket.sin_addr.s_addr)),
            });
        }
        libc::freeifaddrs(list);
    }
    found.sort_by_key(|address| rank(&address.interface));
    found
}

/// Where an interface sits in the list: the ones a person joins first.
fn rank(interface: &str) -> u8 {
    match interface {
        name if name.starts_with("wlan") => 0,
        name if name.starts_with("eth") || name.starts_with("en") => 1,
        _ => 2,
    }
}

/// The address of the Wi-Fi setup hotspot, which the board has on its Wi-Fi
/// while it waits to be told a network.
pub const HOTSPOT_ADDRESS: Ipv4Addr = Ipv4Addr::new(192, 168, 53, 1);

/// Whether the board is running the setup hotspot.
pub fn hotspot_is_up(addresses: &[Address]) -> bool {
    addresses
        .iter()
        .any(|address| address.interface.starts_with("wlan") && address.ip == HOTSPOT_ADDRESS)
}

/// Whether the board is joined to a network over its Wi-Fi: the hotspot does
/// not count.
pub fn wifi_is_joined(addresses: &[Address]) -> bool {
    addresses
        .iter()
        .any(|address| address.interface.starts_with("wlan") && address.ip != HOTSPOT_ADDRESS)
}

/// What the page shows when the board has a network: each interface, with its
/// address in bold below its name. The USB gadget has an address only where the
/// image enables USB networking, so it is listed only there.
///
/// With the setup password, and while joined over Wi-Fi, it adds how to change
/// the network: the setup page is served at the board's address.
pub fn describe(addresses: &[Address], setup_password: Option<&str>) -> String {
    let mut lines: Vec<String> = addresses
        .iter()
        .filter(|address| address.ip != HOTSPOT_ADDRESS)
        .take(2)
        .flat_map(|address| [kind(&address.interface), format!("*{}", address.ip)])
        .collect();
    if lines.is_empty() {
        return "No network".into();
    }
    if let Some(password) = setup_password.filter(|_| wifi_is_joined(addresses)) {
        lines.extend([
            "Change Wi-Fi in a browser".into(),
            "Setup password".into(),
            format!("*{password}"),
        ]);
    }
    lines.join("\n")
}

fn kind(interface: &str) -> String {
    match interface {
        name if name.starts_with("wlan") => "Wi-Fi".into(),
        name if name.starts_with("eth") || name.starts_with("en") => "Ethernet".into(),
        name if name.starts_with("usb") => "USB".into(),
        name => name.into(),
    }
}

/// How a phone joins the setup hotspot.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Credentials {
    pub ssid: String,
    pub password: String,
    /// `WIFI:T:WPA;S:<ssid>;P:<password>;;`, which phones read from a QR code.
    pub payload: String,
}

impl Credentials {
    /// The credentials in the setup tool's payload. A name or password that
    /// needs escaping is refused: the tool makes neither.
    pub fn parse(payload: &str) -> Option<Self> {
        let fields = payload.strip_prefix("WIFI:")?.strip_suffix(";;")?;
        if fields.contains('\\') {
            return None;
        }
        let mut ssid = None;
        let mut password = None;
        for field in fields.split(';') {
            match field.split_once(':') {
                Some(("S", value)) => ssid = Some(value),
                Some(("P", value)) => password = Some(value),
                _ => {}
            }
        }
        let (ssid, password) = (
            ssid.filter(|s| !s.is_empty())?,
            password.filter(|p| !p.is_empty())?,
        );
        Some(Self {
            ssid: ssid.into(),
            password: password.into(),
            payload: payload.into(),
        })
    }

    /// What the page says: the network to join, its password and where to go
    /// next. The lines that start with `*` are the ones to read out.
    pub fn instructions(&self) -> String {
        format!(
            "Join this Wi-Fi\n*{}\nPassword\n*{}\nThen open\n*{HOTSPOT_ADDRESS}",
            self.ssid, self.password
        )
    }
}

/// Leaves the Wi-Fi network and brings the setup hotspot back. The script
/// restarts the setup service, which takes a few seconds, so it is not waited
/// for.
pub fn disconnect() {
    if let Err(error) = Command::new(DISCONNECT_COMMAND)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
    {
        eprintln!("noctum: could not run {DISCONNECT_COMMAND}: {error}");
    }
}

/// The hotspot's login, from the setup tool of the Orange Pi images. It holds
/// the hotspot's password: it goes to the screen and nowhere else.
pub fn setup_credentials() -> Option<Credentials> {
    let output = Command::new(SETUP_CODE_COMMAND)
        .arg("--payload")
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    Credentials::parse(String::from_utf8(output.stdout).ok()?.trim())
}

/// A code the panel can draw: its size and its modules, row by row, most
/// significant bit first.
pub struct Code {
    pub size: usize,
    pub modules: Vec<u8>,
}

impl Code {
    /// `text` as the smallest code at the lowest error correction, or `None` if
    /// the panel cannot hold it.
    pub fn encode(text: &str) -> Option<Self> {
        let code = QrCode::encode_text(text, QrCodeEcc::Low).ok()?;
        let size = usize::try_from(code.size()).ok()?;
        if size > QR_MAX_SIZE {
            return None;
        }
        let mut modules = vec![0u8; (size * size).div_ceil(8)];
        for y in 0..size {
            for x in 0..size {
                if code.get_module(x as i32, y as i32) {
                    let index = y * size + x;
                    modules[index / 8] |= 0x80 >> (index % 8);
                }
            }
        }
        Some(Self { size, modules })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn address(interface: &str, last: u8) -> Address {
        Address {
            interface: interface.into(),
            ip: Ipv4Addr::new(192, 168, 1, last),
        }
    }

    #[test]
    fn a_hotspot_code_fits_the_panel_with_its_corners_marked() {
        let code =
            Code::encode("WIFI:T:WPA;S:Noctum-Setup-ABCDEF;P:0123456789abcdef0123;;").unwrap();
        assert!((21..=QR_MAX_SIZE).contains(&code.size));
        assert_eq!(code.modules.len(), (code.size * code.size).div_ceil(8));
        let dark = |x: usize, y: usize| {
            let index = y * code.size + x;
            code.modules[index / 8] >> (7 - index % 8) & 1 == 1
        };
        // The finder pattern: a dark ring around a dark centre, at three corners.
        for (left, top) in [(0, 0), (code.size - 7, 0), (0, code.size - 7)] {
            assert!(dark(left, top) && dark(left + 6, top + 6) && dark(left + 3, top + 3));
            assert!(!dark(left + 1, top + 1));
        }
    }

    #[test]
    fn text_too_long_for_the_panel_gives_no_code() {
        assert!(Code::encode(&"x".repeat(400)).is_none());
    }

    #[test]
    fn the_wifi_comes_before_the_cable_and_the_gadget() {
        let mut found = vec![address("usb0", 1), address("eth0", 2), address("wlan0", 3)];
        found.sort_by_key(|address| rank(&address.interface));
        let names: Vec<_> = found
            .iter()
            .map(|address| address.interface.as_str())
            .collect();
        assert_eq!(names, ["wlan0", "eth0", "usb0"]);
    }

    #[test]
    fn each_network_is_a_name_and_its_address() {
        assert_eq!(
            describe(&[address("wlan0", 23), address("eth0", 7)], None),
            "Wi-Fi\n*192.168.1.23\nEthernet\n*192.168.1.7"
        );
        assert_eq!(describe(&[], None), "No network");
    }

    #[test]
    fn the_usb_address_is_listed_only_where_the_image_gives_one() {
        let usb = Address {
            interface: "usb0".into(),
            ip: Ipv4Addr::new(192, 168, 42, 1),
        };
        assert_eq!(
            describe(&[address("wlan0", 23)], None),
            "Wi-Fi\n*192.168.1.23"
        );
        assert_eq!(
            describe(&[address("wlan0", 23), usb.clone()], None),
            "Wi-Fi\n*192.168.1.23\nUSB\n*192.168.42.1"
        );
        assert_eq!(describe(&[usb], None), "USB\n*192.168.42.1");
    }

    #[test]
    fn joined_over_wifi_the_page_says_how_to_change_the_network() {
        assert_eq!(
            describe(&[address("wlan0", 23)], Some("pw1234")),
            "Wi-Fi\n*192.168.1.23\nChange Wi-Fi in a browser\nSetup password\n*pw1234"
        );
        // Over a cable alone there is no Wi-Fi to change.
        assert_eq!(
            describe(&[address("eth0", 7)], Some("pw1234")),
            "Ethernet\n*192.168.1.7"
        );
    }

    #[test]
    fn the_hotspot_is_not_a_network_to_be_proud_of() {
        let hotspot = Address {
            interface: "wlan0".into(),
            ip: HOTSPOT_ADDRESS,
        };
        assert!(hotspot_is_up(std::slice::from_ref(&hotspot)));
        assert!(!hotspot_is_up(&[address("wlan0", 23)]));
        assert_eq!(describe(&[hotspot], None), "No network");
        assert!(!wifi_is_joined(&[Address {
            interface: "wlan0".into(),
            ip: HOTSPOT_ADDRESS,
        }]));
        assert!(wifi_is_joined(&[address("wlan0", 23)]));
    }

    const PAYLOAD: &str = "WIFI:T:WPA;S:Noctum Setup A1B2C3;P:abcdefghij0123456789;;";

    #[test]
    fn the_setup_tools_payload_gives_the_name_and_the_password() {
        let credentials = Credentials::parse(PAYLOAD).unwrap();
        assert_eq!(credentials.ssid, "Noctum Setup A1B2C3");
        assert_eq!(credentials.password, "abcdefghij0123456789");
        assert_eq!(credentials.payload, PAYLOAD);
        assert_eq!(
            credentials.instructions(),
            "Join this Wi-Fi\n*Noctum Setup A1B2C3\nPassword\n*abcdefghij0123456789\nThen open\n*192.168.53.1"
        );
    }

    #[test]
    fn a_payload_that_is_not_ours_is_refused() {
        for payload in [
            "",
            "WIFI:T:WPA;S:name;P:;;",
            "WIFI:T:WPA;P:secret;;",
            "WIFI:T:WPA;S:na\\;me;P:secret;;",
            "WIFI:T:WPA;S:name;P:secret;",
            "Wi-Fi setup code unavailable",
        ] {
            assert_eq!(Credentials::parse(payload), None, "{payload:?}");
        }
    }

    #[test]
    fn the_machines_interfaces_can_be_listed() {
        for address in addresses() {
            assert!(!address.interface.is_empty());
        }
    }
}
