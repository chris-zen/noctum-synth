//! Marks the code that has an audio deadline, so that a linker script can put
//! it in fast memory without knowing any function or module name.
//!
//! On a bare-metal target the function goes to a section named
//! `.text.audio_rate.<function>` or `.text.control_rate.<function>`. A linker
//! script with no rule for them leaves them with the rest of the code, and on a
//! hosted target the attributes do nothing.
//!
//! A function that is inlined goes wherever its caller is, so only the functions
//! the compiler keeps on their own need a mark.

use proc_macro::{TokenStream, TokenTree};

/// Work done for every audio sample or block.
#[proc_macro_attribute]
pub fn audio_rate(_attribute: TokenStream, item: TokenStream) -> TokenStream {
    place("audio_rate", item)
}

/// Work done at the control rate: envelopes, LFOs, modulation. A linker script
/// may keep it in slower memory when the audio code alone fills the fast one.
#[proc_macro_attribute]
pub fn control_rate(_attribute: TokenStream, item: TokenStream) -> TokenStream {
    place("control_rate", item)
}

fn place(rate: &str, item: TokenStream) -> TokenStream {
    let name = function_name(item.clone()).expect("mark a function");
    let mut marked: TokenStream = format!(
        "#[cfg_attr(target_os = \"none\", unsafe(link_section = \".text.{rate}.{name}\"))]"
    )
    .parse()
    .expect("a valid attribute");
    marked.extend(item);
    marked
}

/// The identifier after the item's `fn` keyword.
fn function_name(item: TokenStream) -> Option<String> {
    let mut tokens = item.into_iter();
    tokens.find(|token| matches!(token, TokenTree::Ident(ident) if ident.to_string() == "fn"))?;
    tokens.next().map(|token| token.to_string())
}
