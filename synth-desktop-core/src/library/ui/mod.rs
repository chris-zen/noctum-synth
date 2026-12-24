//! egui widgets over the library. [`Browser`] holds what is on show and says
//! what the user asked for: loading is the app's to do, managing the library is
//! [`Manager`]'s.

mod breadcrumb;
mod browser;
mod command;
mod folders;
#[cfg(test)]
mod interaction_tests;
mod manage;
mod menu;
mod rename;
mod save_dialog;

pub use crate::library::ui::{
    breadcrumb::{Breadcrumb, breadcrumb},
    browser::{Browser, BrowserAction, BrowserKey, BrowserSettings, take_browser_keys},
    command::{Command, Dragged, Item},
    manage::{Change, Manager},
    save_dialog::{SaveDialog, SaveDialogAction},
};
