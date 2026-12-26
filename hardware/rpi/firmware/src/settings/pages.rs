//! The pages of the settings view, as the panel draws them.
//!
//! Which page and item a [`SettingChange`](synth_prophet_rev2_panel::ui::settings::SettingChange)
//! names is the position here: the numbers below say which is which.

use synth_prophet_rev2_panel::ui::settings::{Apply, ItemKind, ItemSpec, PageSpec};

pub const AUDIO: u8 = 0;
pub const MIDI: u8 = 1;
pub const REMOTE: u8 = 2;
pub const PATCHES: u8 = 3;
pub const NETWORK: u8 = 4;
pub const SYSTEM: u8 = 5;

/// The audio page's output, whose options are [`OUTPUTS`].
pub const OUTPUT: u8 = 0;
/// The audio page's filter oversampling, whose options are [`OVERSAMPLING`].
pub const FILTER_OVERSAMPLING: u8 = 1;
/// The MIDI page's port, whose options are "Auto" and the ports there are.
pub const PORT: u8 = 0;
/// The MIDI page's channel, whose options are [`CHANNELS`].
pub const CHANNEL: u8 = 1;
/// The MIDI page's switch, whose options are [`SWITCH`]: layer A on the channel
/// above and layer B on the next.
pub const MULTI_MODE: u8 = 2;
/// The remote page's switch, whose options are [`SWITCH`].
pub const REMOTE_ENABLED: u8 = 0;
/// The remote page's port, whose options are "Auto" and the ports there are.
pub const REMOTE_PORT: u8 = 1;
/// The remote page's channel, whose options are [`CHANNELS`].
pub const REMOTE_CHANNEL: u8 = 2;
/// The patches page's switch, whose options are [`SWITCH`]: whether the cursor
/// loads the program it lands on.
pub const AUTOLOAD: u8 = 0;
/// The network page's words, over two columns.
pub const ADDRESS: u8 = 0;
/// The network page's QR code, in the columns beside them.
pub const SETUP_CODE: u8 = 2;
/// The network page's button that leaves the Wi-Fi network, under the QR code's
/// place: it is there only while joined to a network.
pub const DISCONNECT: u8 = 3;
/// The system page's button.
pub const REBOOT: u8 = 0;

pub const OUTPUTS: [&str; 2] = ["Onboard", "USB"];
pub const CHANNELS: [&str; 17] = [
	"Omni", "1", "2", "3", "4", "5", "6", "7", "8", "9", "10", "11", "12", "13", "14", "15", "16",
];

pub const SWITCH: [&str; 2] = ["Off", "On"];
/// In the order of [`oversampling::CHOICES`](crate::oversampling::CHOICES).
pub const OVERSAMPLING: [&str; 3] = ["Off", "x2", "x4"];

pub static PAGES: [PageSpec; 6] = [
	PageSpec {
		title: "Audio",
		items: &[
			ItemSpec {
				label: "Output",
				kind: ItemKind::Choice {
					options: &OUTPUTS,
					apply: Apply::OnApply,
				},
			},
			ItemSpec {
				label: "Oversampling",
				kind: ItemKind::Choice {
					options: &OVERSAMPLING,
					apply: Apply::OnApply,
				},
			},
		],
	},
	PageSpec {
		title: "MIDI",
		items: &[
			ItemSpec {
				label: "Input",
				kind: ItemKind::Choice {
					options: &["Auto"],
					apply: Apply::OnApply,
				},
			},
			ItemSpec {
				label: "Channel",
				kind: ItemKind::Value {
					options: &CHANNELS,
					apply: Apply::Now,
				},
			},
			ItemSpec {
				label: "Multi Mode",
				kind: ItemKind::Value {
					options: &SWITCH,
					apply: Apply::Now,
				},
			},
		],
	},
	PageSpec {
		title: "Remote",
		items: &[
			ItemSpec {
				label: "Remote",
				kind: ItemKind::Value {
					options: &SWITCH,
					apply: Apply::Now,
				},
			},
			ItemSpec {
				label: "Input",
				kind: ItemKind::Choice {
					options: &["Auto"],
					apply: Apply::OnApply,
				},
			},
			ItemSpec {
				label: "Channel",
				kind: ItemKind::Value {
					options: &CHANNELS,
					apply: Apply::Now,
				},
			},
		],
	},
	PageSpec {
		title: "Patches",
		items: &[ItemSpec {
			label: "Autoload",
			kind: ItemKind::Value {
				options: &SWITCH,
				apply: Apply::Now,
			},
		}],
	},
	PageSpec {
		title: "Network",
		items: &[
			ItemSpec {
				label: "Network",
				kind: ItemKind::Info { span: 2 },
			},
			// Under the words above.
			ItemSpec {
				label: "",
				kind: ItemKind::Info { span: 1 },
			},
			ItemSpec {
				label: "Scan to join",
				kind: ItemKind::Qr,
			},
			ItemSpec {
				label: "Wi-Fi",
				kind: ItemKind::Action {
					button: "Disconnect",
					confirm: Some("The Mini leaves the Wi-Fi network."),
				},
			},
		],
	},
	PageSpec {
		title: "System",
		items: &[ItemSpec {
			label: "Restart",
			kind: ItemKind::Action {
				button: "Reboot",
				confirm: Some("Patch edits that are not saved are lost."),
			},
		}],
	},
];
