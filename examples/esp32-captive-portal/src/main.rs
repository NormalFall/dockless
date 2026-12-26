#![no_std]
#![no_main]
#![deny(
    clippy::mem_forget,
    reason = "mem::forget is generally not safe to do with esp_hal types, especially those \
    holding buffers for the duration of a data transfer."
)]
#![deny(clippy::large_stack_frames)]

use core::net::SocketAddrV4;
use core::{cell::Cell, net::Ipv4Addr};

use alloc::string::{String, ToString};

use log::info;

use embassy_executor::Spawner;
use embassy_sync::blocking_mutex::{Mutex, raw::CriticalSectionRawMutex};
use embassy_time::{Duration, Timer};
use esp_backtrace as _;
use esp_hal::clock::CpuClock;
use esp_hal::rng::Rng;
use esp_hal::timer::timg::TimerGroup;
use esp_radio::wifi::ap::AccessPointConfig;
use esp_radio::wifi::{ControllerConfig, Interface, Ssid};

use embassy_net::{Ipv4Cidr, Runner, Stack, StackResources, StaticConfigV4};
use edge_nal::TcpBind;
use edge_nal_embassy::{Tcp, TcpBuffers, Udp, UdpBuffers};

use nodule_portal::webserver::{
    Config, Server,
    rules::{FallbackType, Rule, RuleType},
};
use nodule_portal::{ConfigsRoot, DataLayoutConfig, PageHandle, SecretStr};
use serde::{Deserialize, Serialize};

extern crate alloc;

macro_rules! mk_static {
    ($t:ty,$val:expr) => {{
        static STATIC_CELL: static_cell::StaticCell<$t> = static_cell::StaticCell::new();
        #[deny(unused_attributes)]
        let x = STATIC_CELL.uninit().write(($val));
        x
    }};
}

const IP: Ipv4Addr = Ipv4Addr::new(192, 168, 2, 1);

esp_bootloader_esp_idf::esp_app_desc!();

#[allow(
    clippy::large_stack_frames,
    reason = "it's not unusual to allocate larger buffers etc. in main"
)]
#[esp_rtos::main]
async fn main(spawner: Spawner) -> ! {
    esp_println::logger::init_logger_from_env();

    let rng = Rng::new();

    let config = esp_hal::Config::default().with_cpu_clock(CpuClock::max());
    let peripherals = esp_hal::init(config);

    esp_alloc::heap_allocator!(#[esp_hal::ram(reclaimed)] size: 66320);

    let timg0 = TimerGroup::new(peripherals.TIMG0);
    esp_rtos::start(timg0.timer0, peripherals.FROM_CPU_INTR0);

    info!("Embassy initialized!");

    let initial_config = esp_radio::wifi::Config::AccessPoint(
        AccessPointConfig::default()
            .with_ssid(Ssid::try_from("CaptivePortal").unwrap())
            // .with_password("HelloWorld".to_string())
            .with_authentication(esp_radio::wifi::AuthenticationMethodConfig::Open)
            .with_ssid_hidden(false),
    );

    let controller_config = ControllerConfig::default().with_initial_config(initial_config);
    let mut wifi_controller =
        esp_radio::wifi::WifiController::new(peripherals.WIFI, controller_config)
            .expect("Failed to initialize Wi-Fi controller");

    // Some cheap boards fails to provide enough power the keep the default power
    let _ = wifi_controller.set_max_tx_power(32);

    let wifi_interface = esp_radio::wifi::Interface::access_point();
    let ap_config = embassy_net::Config::ipv4_static(StaticConfigV4 {
        address: Ipv4Cidr::new(IP, 24),
        gateway: None,
        dns_servers: Default::default(),
    });
    let stack_ressources = mk_static!(StackResources::<8>, StackResources::new());
    let (ap_stack, ap_runner) = embassy_net::new(
        wifi_interface,
        ap_config,
        stack_ressources,
        rng.random() as u64,
    );

    // Http Server
    let tcp_buf = TcpBuffers::<4, 4096, 4096>::new();
    let webserver_socket = Tcp::new(ap_stack, &tcp_buf);
    let webserver_bind = webserver_socket
        .bind(core::net::SocketAddr::V4(SocketAddrV4::new(IP, 80)))
        .await
        .unwrap();

    // Captive portal
    let udp_buf = mk_static!(UdpBuffers<2>, UdpBuffers::new());
    let portal_socket = Udp::new(ap_stack, udp_buf);

    info!("Network stack initialized!");

    spawner.spawn(net_task(ap_runner).unwrap());
    spawner.spawn(run_dhcp(ap_stack).unwrap());
    spawner.spawn(captive_portal(portal_socket).unwrap());

    let server_config = Config::new().with_rules(const {
        &[Rule::new(
            "*",
            RuleType::Fallback(FallbackType::Redirect("http://192.168.2.1/login.html")),
        )]
    });
    let mut server = Server::<2048>::new();

    loop {
        let files = Root::file_table();
        let router = Root::router(AppState::default());

        server
            .run(webserver_bind, server_config, files, router)
            .await;
    }
}

#[embassy_executor::task]
async fn run_dhcp(stack: Stack<'static>) {
    use core::net::{Ipv4Addr, SocketAddrV4};

    use edge_dhcp::{
        io::DEFAULT_SERVER_PORT,
        server::{Server, ServerOptions},
    };
    use edge_nal::UdpBind;
    use edge_nal_embassy::{Udp, UdpBuffers};

    let mut buf = [0u8; 1500];

    let mut gw_buf = [Ipv4Addr::UNSPECIFIED];

    let buffers = UdpBuffers::<3, 1024, 1024, 10>::new();
    let unbound_socket = Udp::new(stack, &buffers);
    let mut bound_socket = unbound_socket
        .bind(core::net::SocketAddr::V4(SocketAddrV4::new(
            Ipv4Addr::UNSPECIFIED,
            DEFAULT_SERVER_PORT,
        )))
        .await
        .unwrap();

    let mut server_options = ServerOptions::new(IP, Some(&mut gw_buf));
    server_options.dns = &[IP];
    loop {
        _ = edge_dhcp::io::server::run(
            &mut Server::<_, 64>::new_with_et(IP),
            &server_options,
            &mut bound_socket,
            &mut buf,
        )
        .await
        .inspect_err(|e| log::warn!("DHCP server error: {e:?}"));
        Timer::after(Duration::from_millis(500)).await;
    }
}

#[embassy_executor::task]
async fn captive_portal(socket: Udp<'static>) {
    let mut tx_buf = [0; 512];
    let mut rx_buf = [0; 512];

    edge_captive::io::run(
        &socket,
        core::net::SocketAddr::V4(SocketAddrV4::new(IP, 53)),
        &mut tx_buf,
        &mut rx_buf,
        IP,
        core::time::Duration::from_hours(1),
    )
    .await
    .unwrap();
}

#[embassy_executor::task]
async fn net_task(mut runner: Runner<'static, Interface>) {
    runner.run().await
}

struct AppState {
    wifi: Mutex<CriticalSectionRawMutex, Cell<WifiConfig>>,
    mqtt: Mutex<CriticalSectionRawMutex, Cell<MqttConfig>>,
}

impl Default for AppState {
    fn default() -> Self {
        Self {
            wifi: Mutex::new(Default::default()),
            mqtt: Mutex::new(Default::default()),
        }
    }
}

#[derive(DataLayoutConfig, Serialize, Deserialize, Clone, Debug)]
struct WifiConfig {
    ssid: String,
    passphrase: SecretStr<String>,
    channel: u8,
}

impl Default for WifiConfig {
    fn default() -> Self {
        Self {
            ssid: "my-network".to_string().into(),
            passphrase: "supersecret".to_string().into(),
            channel: 6,
        }
    }
}

impl PageHandle<AppState> for WifiConfig {
    type Error = ();

    async fn on_new_config(self, state: &AppState) -> Result<(), Self::Error> {
        info!("New wifi config: {self:?}");
        state.wifi.lock(|f| {
            f.replace(self);
        });
        Ok(())
    }

    async fn load_config(state: &AppState) -> Self {
        state.wifi.lock(|f| {
            let v = f.take();
            f.set(v.clone());
            v
        })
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
        info!("New mqtt config: {self:?}");
        state.mqtt.lock(|f| {
            f.replace(self);
        });
        Ok(())
    }

    async fn load_config(state: &AppState) -> Self {
        state.mqtt.lock(|f| {
            let v = f.take();
            f.set(v.clone());
            v
        })
    }
}

#[derive(ConfigsRoot)]
#[configs_root(state = AppState)]
struct Root {
    #[allow(unused)]
    wifi: WifiConfig,
    #[allow(unused)]
    mqtt: MqttConfig,
}
