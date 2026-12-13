//! Platform-independent state and rules behind the welcome tour and the settings window.

// The windows that use these rules exist only on Windows; elsewhere the tests still run them.
#![cfg_attr(not(windows), allow(dead_code))]

pub(crate) mod chord;
pub(crate) mod color;
pub(crate) mod icons;
pub(crate) mod insights;
pub(crate) mod motion;
pub(crate) mod preview_bar;
pub(crate) mod settings;
pub(crate) mod text;
pub(crate) mod titles;
pub(crate) mod welcome;
pub(crate) mod welcome_layout;
pub(crate) mod window_request;
