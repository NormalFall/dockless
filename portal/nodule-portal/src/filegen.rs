extern crate alloc;

use core::{fmt::Debug, marker::PhantomData};

use log::{error, warn};

use serde::{Deserialize, Serialize, de::DeserializeOwned};
use dockless::{
    ApiConnection, Header,
    filemanager::FileTable,
    router::{Handler, RouteSource},
};

use crate::auth::AuthManager;

pub const INDEX_HTML_STR: &str = include_str!("../../web-ressources/config-page/index.html");
pub const INDEX_HTML: &[u8] = INDEX_HTML_STR.as_bytes();
pub const APP_JS: &[u8] = include_bytes!("../../web-ressources/config-page/app.js");
pub const LOGIN_HTML_STR: &str = include_str!("../../web-ressources/login-page/index.html");
pub const LOGIN_HTML: &[u8] = LOGIN_HTML_STR.as_bytes();
pub const LOGIN_JS: &[u8] = include_bytes!("../../web-ressources/login-page/login.js");
pub const STYLES_CSS: &[u8] = include_bytes!("../../web-ressources/styles.css");
pub const ICON_SVG: &[u8] = include_bytes!("../../web-ressources/Rust_logo.svg");

pub const PAGE_SCRIPT: (&str, &[u8]) = ("/scripts/config.js", APP_JS);

/// Connects a configuration root to the portal's file table and API routes.
///
/// # Usage
///
/// Implement this trait with `#[derive(ConfigsRoot)]` on a struct whose named
/// fields are configuration sections. Each section type must implement
/// [`PageHandle`]. The derive generates:
///
/// - one HTML page per section (for example `/wifi.html`)
/// - `GET /api/config/<section>` to load a section
/// - `POST /api/update/<section>` to validate and save a section
/// - `/api/login` and `/api/validate_token` for authentication
/// - `/layout`, used by the shared frontend to build navigation
/// - `/login.html` plus the shared HTML, CSS, and JavaScript assets
///
/// ```rust,ignore
/// use configuration_portal::{
///     ConfigsRoot, DataLayoutConfig, PageHandle,
///     auth::{AuthManager, NoAuth},
/// };
///
/// struct AppState {
///     wifi: WifiConfig,
/// }
///
/// impl Default for AppState {
///     fn default() -> Self {
///         Self { wifi: WifiConfig::default() }
///     }
/// }
///
/// #[derive(DataLayoutConfig, Default, serde::Serialize, serde::Deserialize)]
/// struct WifiConfig {
///     ssid: String,
/// }
///
/// impl PageHandle<AppState> for WifiConfig {
///     type Error = ();
///
///     async fn on_new_config(self, state: &AppState) -> Result<(), Self::Error> {
///         // Persist the new configuration here.
///         Ok(())
///     }
///
///     async fn load_config(state: &AppState) -> Self {
///         // Return the current configuration here.
///         WifiConfig::default()
///     }
/// }
///
/// #[derive(ConfigsRoot)]
/// #[configs_root(state = AppState, auth = NoAuth)]
/// struct Root {
///     wifi: WifiConfig,
///     #[page = "/network/"]
///     network: WifiConfig,
/// }
///
/// let files = Root::file_table();
/// let routes = Root::router(AppState::default());
/// ```
///
/// # Macros
///
/// - [`#[derive(ConfigsRoot)]`](macro@crate::ConfigsRoot): implements this
///   trait. It accepts these helper attributes:
///   - `#[configs_root(state = Type)]` on the root struct: pins the application
///     state type.
///   - `#[configs_root(auth = Type)]` on the root struct: selects the
///     [`AuthManager`] implementation. It defaults to
///     [`NoAuth`](crate::auth::NoAuth).
///   - `#[configs_root(page = "/path")]` on a section field: overrides that
///     section's page path.
///   - `#[page = "/path"]` on a section field: shorthand for the same path
///     override.
/// - [`#[derive(DataLayoutConfig)]`](macro@crate::DataLayoutConfig): implements
///   the layout metadata used to render a section's form. It supports structs
///   and enums, including unit and single-field tuple enum variants.
///
/// Each generated section page calls `PageHandle::load_config` when it opens
/// and `PageHandle::on_new_config` when the form is submitted.
pub trait ConfigsRoot<S> {
    type Routes: RouteSource<S>;

    fn file_table() -> FileTable;

    fn router(state: S) -> ::dockless::router::ApiRouterBuilder<S, Self::Routes>;
}

/// Convert type into form descriptor
pub trait DataLayoutConfig {
    const TYPE: &'static str;
    const DATA: &'static str;
    const REQUIRED: bool;
    const TYPE_IS_SUBSECTION: bool = false;
    const RESTRICTION: &'static str = "";
}

macro_rules! data_layout {
    ($layout_type:literal $(,)?) => {};
    ($layout_type:literal, $type:ty $(, $other_types:ty)* $(,)?) => {
        impl DataLayoutConfig for $type {
            const TYPE: &'static str = $layout_type;
            const DATA: &'static str = "null";
            const REQUIRED: bool = true;
        }

        data_layout!($layout_type $(, $other_types)*);
    };
}

data_layout!("number", usize, u64, u32, u16, u8, i64, i32, i16, i8);

#[cfg(feature = "alloc")]
data_layout!("string", alloc::string::String);

impl<const N: usize> DataLayoutConfig for ::heapless::String<N> {
    const TYPE: &'static str = "string";
    const DATA: &'static str = "null";
    const REQUIRED: bool = true;
}

data_layout!("bool", bool);

pub trait PageHandle<S>: DataLayoutConfig + for<'a> Deserialize<'a> + Serialize {
    type Error: Debug;

    /// Called when a new config is received.
    /// Validate the data here.
    async fn on_new_config(self, state: &S) -> Result<(), Self::Error>;

    /// Called when the page loads. Gives the preloaded fields
    async fn load_config(state: &S) -> Self;
}

impl<T: DataLayoutConfig> DataLayoutConfig for Option<T> {
    const TYPE: &'static str = T::TYPE;
    const DATA: &'static str = T::DATA;
    const REQUIRED: bool = false;
}

/// #### Wrapper for string types. Usefull to create password fields
/// 
/// Changes the config UI to display dots instead of the raw password
/// and sends bogus data to the UI when loading the field.
/// > WARNING: If the password field is left untouched ``"<redacted>"`` will be return.
#[derive(Debug, Clone)]
pub struct SecretStr<S: AsRef<str> + DeserializeOwned + DataLayoutConfig>(S);

impl<S: AsRef<str> + DeserializeOwned + DataLayoutConfig> From<S> for SecretStr<S> {
    fn from(value: S) -> Self {
        SecretStr(value)
    }
}

impl<S: AsRef<str> + DeserializeOwned + DataLayoutConfig> Serialize for SecretStr<S> {
    fn serialize<SE>(&self, serializer: SE) -> Result<SE::Ok, SE::Error>
    where
        SE: serde::Serializer
    {
        serializer.serialize_str("<redacted>")
    }
}

impl<'a, S: AsRef<str> + DeserializeOwned + DataLayoutConfig> Deserialize<'a> for SecretStr<S> {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'a>
    {
        let s = S::deserialize(deserializer)?;
        Ok(SecretStr(s))
    }
}

impl<S: AsRef<str> + DeserializeOwned + DataLayoutConfig> DataLayoutConfig for SecretStr<S> {
    const TYPE: &'static str = S::TYPE;
    const DATA: &'static str = S::DATA;
    const REQUIRED: bool = S::REQUIRED;
    const RESTRICTION: &'static str = r#""password": true"#;
}

/// Route handler for one config section `P`. Used by `#[derive(ConfigsRoot)]`.
pub struct ConfigChange<P>(PhantomData<fn() -> P>);

impl<P> ConfigChange<P> {
    pub const fn new() -> Self {
        Self(PhantomData)
    }
}

impl<S, P: PageHandle<S>> Handler<S> for ConfigChange<P> {
    async fn call(&self, conn: &mut ApiConnection<'_, '_>, state: &S) {
        let body = conn.body();
        let parse_attempt = serde_json_core::from_slice::<P>(body);

        let update_result = match parse_attempt {
            Ok((data, _size)) => P::on_new_config(data, state).await,
            Err(e) => {
                warn!("Received malformed request: {}", e);
                let _ = conn.send_response(
                    400,
                    Header::new().content_type("application/json"),
                    b"{ \"error\": \"Received malformed request\"}",
                );
                return;
            }
        };

        let _ = match update_result {
            Ok(_) => conn.send_response(200, Header::new(), &[]),
            Err(e) => {
                error!("Failed to handle new config: {:?}", e);
                conn.send_response(500, Header::new(), &[])
            }
        };
    }
}

/// GET handler that serves the current config for one section `P`, loaded from
/// the shared app state via `PageHandle::load_config` and serialized as JSON.
/// `N` is the stack buffer used to serialize the response (default 2048 bytes).
pub struct LoadConfig<P, const N: usize = 2048>(PhantomData<fn() -> P>);

impl<P, const N: usize> LoadConfig<P, N> {
    pub const fn new() -> Self {
        Self(PhantomData)
    }
}

impl<S, P: PageHandle<S>, const N: usize> Handler<S> for LoadConfig<P, N> {
    async fn call(&self, conn: &mut ApiConnection<'_, '_>, state: &S) {
        let config = P::load_config(state).await;
        let mut buf = [0u8; N];
        let _ = match serde_json_core::to_slice(&config, &mut buf) {
            Ok(len) => conn.send_response(
                200,
                Header::new().content_type("application/json"),
                &buf[..len],
            ),
            Err(e) => {
                error!("Failed to serialize config: {:?}", e);
                conn.send_response(
                    500,
                    Header::new().content_type("application/json"),
                    b"{\"error\":\"failed to serialize config\"}",
                )
            }
        };
    }
}

pub struct ValidAPI;

impl<S> Handler<S> for ValidAPI {
    async fn call(&self, conn: &mut ApiConnection<'_, '_>, _state: &S) {
        let _ = conn.send_response(
            200,
            Header::new().content_type("application/json"),
            br#"{"result": "token is valid"}"#,
        );
    }
}

pub struct RootRedirect<S, A: AuthManager<S>> {
    config_page: &'static str,
    _authmanager: PhantomData<A>,
    _state: PhantomData<S>,
}

impl<S, A: AuthManager<S>> RootRedirect<S, A> {
    pub fn new(config_page: &'static str) -> Self {
        Self {
            config_page,
            _authmanager: PhantomData::default(),
            _state: PhantomData::default(),
        }
    }
}

impl<S, A: AuthManager<S>> Handler<S> for RootRedirect<S, A> {
    async fn call(&self, conn: &mut ApiConnection<'_, '_>, _state: &S) {
        // Browser navigations cannot attach an `Authorization` header, so the
        // static config page validates the token client-side and sends users
        // without a valid token to `/login.html`.
        let _ = conn.send_response(303, Header::new().header("Location", self.config_page), &[]);
    }
}
