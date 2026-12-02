use std::{
    sync::Mutex,
    time::{Duration, Instant},
};

use log::info;

use edge_nal::TcpBind;

use serde::{Deserialize, Serialize};
use dockless::{Config, FileNotFoundBehavior, Server};
use nodule_portal::{ConfigsRoot, DataLayoutConfig, PageHandle, auth::AuthManager};

/// Example password. `AuthState::default` stores only its SHA-256 hash.
const AUTH_PASSWORD: &str = "1234";

fn main() {
    env_logger::init_from_env(env_logger::Env::new());

    let mut server = Server::<2048>::new();

    futures_lite::future::block_on(run(&mut server)).unwrap();
}

pub async fn run(server: &mut Server<2048>) -> Result<(), anyhow::Error> {
    let config = Config::new().with_file_not_found_behavior(FileNotFoundBehavior::Nothing);

    let addr = "0.0.0.0:8881";

    info!("Running HTTP server on http://{addr}");

    let acceptor = edge_nal_std::Stack::new()
        .bind(addr.parse().unwrap())
        .await?;

    // Serve the generated per-section config pages and routes from the `Root`
    // config root. `/` itself is not served and returns 404 by default.
    server
        .run(
            acceptor,
            config,
            Root::file_table(),
            Root::router(AppState::default()),
        )
        .await;

    Ok(())
}

#[derive(Default)]
struct AppState {
    auth: Mutex<AuthState>,
    wifi: Mutex<WifiConfig>,
    mqtt: Mutex<MqttConfig>,
}

/// Authentication material kept in the application state.
struct AuthState {
    password_hash: [u8; 32],
    jwt_key: [u8; 32],
    started_at: Instant,
}

impl Default for AuthState {
    fn default() -> Self {
        // Rotate the signing key at each boot and keep it in state.
        let mut jwt_key = [0u8; 32];
        fastrand::fill(&mut jwt_key);

        Self {
            password_hash: hmac_sha256::Hash::hash(AUTH_PASSWORD.as_bytes()),
            jwt_key,
            started_at: Instant::now(),
        }
    }
}

struct AppAuth;

impl AuthManager<AppState> for AppAuth {
    type Error = ();
    const EXPIRATION_TIME: Duration = Duration::from_secs(60 * 60);

    fn get_password_hash(state: &AppState) -> Option<[u8; 32]> {
        Some(state.auth.lock().unwrap().password_hash)
    }

    fn get_timeref(state: &AppState) -> u64 {
        state.auth.lock().unwrap().started_at.elapsed().as_secs()
    }

    fn jwt_signature_key(state: &AppState) -> [u8; 32] {
        state.auth.lock().unwrap().jwt_key
    }
}

#[derive(DataLayoutConfig, Serialize, Deserialize, Clone, Debug)]
struct WifiConfig {
    ssid: String,
    passphrase: String,
    channel: u8,
}

impl Default for WifiConfig {
    fn default() -> Self {
        Self {
            ssid: "my-network".into(),
            passphrase: "supersecret".into(),
            channel: 6,
        }
    }
}

impl PageHandle<AppState> for WifiConfig {
    type Error = ();

    async fn on_new_config(self, state: &AppState) -> Result<(), Self::Error> {
        *state.wifi.lock().unwrap() = self.clone();
        info!("New wifi config: {self:?}");
        Ok(())
    }

    async fn load_config(state: &AppState) -> Self {
        state.wifi.lock().unwrap().clone()
    }
}

#[derive(DataLayoutConfig, Serialize, Deserialize, Clone, Debug, Default)]
struct MqttConfig {
    host: String,
    port: u16,
}

impl PageHandle<AppState> for MqttConfig {
    type Error = ();

    async fn on_new_config(self, state: &AppState) -> Result<(), Self::Error> {
        *state.mqtt.lock().unwrap() = self.clone();
        info!("New mqtt config: {self:?}");
        Ok(())
    }

    async fn load_config(state: &AppState) -> Self {
        state.mqtt.lock().unwrap().clone()
    }
}

#[derive(ConfigsRoot)]
#[configs_root(state = AppState, auth = AppAuth)]
struct Root {
    #[allow(unused)]
    wifi: WifiConfig,
    #[allow(unused)]
    mqtt: MqttConfig,
}
