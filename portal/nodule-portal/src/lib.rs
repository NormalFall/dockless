#![no_std]
#![allow(async_fn_in_trait)]

pub mod auth;
pub mod filegen;
/// Full re-export of dockless
pub mod webserver;

pub use filegen::{
    ConfigsRoot, DataLayoutConfig, SecretStr, PageHandle, APP_JS, ICON_SVG, INDEX_HTML,
    INDEX_HTML_STR, LOGIN_HTML, LOGIN_HTML_STR, LOGIN_JS, STYLES_CSS, 
};

pub use nodule_portal_macros::{ConfigsRoot, DataLayoutConfig};
pub use const_format;