//! Regenerates the messages of `noctum-protocol` from its schema. The result is
//! committed, so only a change of the schema needs this, and `protoc`.
//!
//! ```text
//! cargo run -p noctum-tools --bin noctum_protogen
//! ```

use std::path::Path;

use micropb_gen::{Config, Generator};

/// Longest text and most bytes of a field.
const MAX_BYTES: [(&str, u32); 14] = [
    ("Header.name", 32),
    ("Header.author", 32),
    ("Header.comment", 256),
    ("Common.name", 32),
    ("AssetRef.name", 32),
    ("AssetRef.id", 32),
    ("Pattern.name", 32),
    ("Capabilities.name", 32),
    ("Screen.data", 384),
    ("Settings.name", 32),
    ("Set.text", 32),
    ("Status.firmware", 24),
    ("Status.error", 96),
    ("Entry.name", 32),
];

/// Most entries of a repeated field, and the bytes of the steps of a row.
const MAX_LEN: [(&str, u32); 11] = [
    ("Header.tags", 8),
    ("Layer.assets", 4),
    ("Hesper.values", 128),
    ("Hesper.mods", 24),
    ("Hesper.chord", 16),
    ("Selkie.values", 128),
    ("TalosSound.values", 16),
    ("TalosVoice.mix", 12),
    ("Talos.voices", 8),
    ("Talos.kit", 32),
    ("Capabilities.instruments", 4),
];

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let crate_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../noctum-protocol");
    let proto_dir = crate_dir.join("proto");
    let mut generator = Generator::new();
    generator.use_container_heapless();
    for (field, bytes) in MAX_BYTES {
        generator.configure(&format!(".noctum.{field}"), Config::new().max_bytes(bytes));
    }
    for (field, len) in MAX_LEN {
        generator.configure(&format!(".noctum.{field}"), Config::new().max_len(len));
    }
    generator.configure(".noctum.Header.tags.elem", Config::new().max_bytes(24));
    generator.configure(".noctum.Row.steps", Config::new().max_bytes(600));
    generator.configure(".noctum.File", Config::new().skip(true));
    generator.add_protoc_arg(format!("-I{}", proto_dir.display()));
    let out = crate_dir.join("src/format/generated.rs");
    generator.compile_protos(&[proto_dir.join("noctum.proto")], out)?;
    Ok(())
}
