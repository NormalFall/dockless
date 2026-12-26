use std::sync::Mutex;
use std::time::UNIX_EPOCH;

use log::info;

use edge_nal::TcpBind;
use dockless::{
    filemanager::mk_webserver_table,
    router::{ApiRouterBuilder, Handler},
    ApiConnection, Config, Header, Method, Server,
    rules::{FallbackType, Rule, RuleType},
};

/// Per-server application state.
///
/// `ApiRouterBuilder::with_state` lifts shared data out of a global `static`
/// and hands every registered route a `&State` through its `Handler` impl.
pub struct State {
    /// Previous (total, idle) jiffies from /proc/stat, used to compute CPU
    /// usage between successive requests. The first request reports 0%.
    last_cpu: Mutex<Option<(u64, u64)>>,
}

impl State {
    pub fn new() -> Self {
        Self {
            last_cpu: Mutex::new(None),
        }
    }
}

fn main() {
    env_logger::init_from_env(env_logger::Env::new());

    let mut server = Server::new();

    futures_lite::future::block_on(run(&mut server)).unwrap();
}

pub async fn run(server: &mut Server<1024>) -> Result<(), anyhow::Error> {
    let config = Config::new().with_rules(const {
        &[Rule::new(
            "*",
            RuleType::Fallback(FallbackType::Serve("/")),
        )]
    });
    let file_table = mk_webserver_table!("./www", index_fallback = true);

    let router = ApiRouterBuilder::new()
        .with_state(State::new())
        .route(Method::Get, "/api/time", TimeApi)
        .route(Method::Get, "/api/sysinfo", SysInfo);

    let addr = "0.0.0.0:8881";

    info!("Running HTTP server on http://{addr}");

    let acceptor = edge_nal_std::Stack::new()
        .bind(addr.parse().unwrap())
        .await?;

    server.run(acceptor, config, file_table, router).await;

    Ok(())
}

/// Named request handlers. Each implements `Handler<State>` so it receives the
/// shared `&State` instead of reaching for a global variable.
struct TimeApi;

impl Handler<State> for TimeApi {
    async fn call(&self, conn: &mut ApiConnection<'_, '_>, _state: &State) {
        let time = format!(
            "time: {}",
            std::time::SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_secs()
        );
        let _ = conn.send_response(
            200,
            Header::new().content_type("text/plain"),
            &time.into_bytes(),
        );
    }
}

struct SysInfo;

impl Handler<State> for SysInfo {
    async fn call(&self, conn: &mut ApiConnection<'_, '_>, state: &State) {
        let cpu = state.cpu_percent();
        let (mem_total, mem_available) = read_meminfo();
        let mem_used = mem_total.saturating_sub(mem_available);

        let uptime = std::fs::read_to_string("/proc/uptime")
            .ok()
            .and_then(|s| s.split_whitespace().next()?.parse::<f64>().ok())
            .unwrap_or(0.0);

        let load: Vec<f64> = std::fs::read_to_string("/proc/loadavg")
            .unwrap_or_default()
            .split_whitespace()
            .take(3)
            .filter_map(|s| s.parse().ok())
            .collect();
        let load_at = |i: usize| load.get(i).copied().unwrap_or(0.0);

        let hostname = std::fs::read_to_string("/proc/sys/kernel/hostname")
            .unwrap_or_default()
            .trim()
            .replace('\\', "\\\\")
            .replace('"', "\\\"");

        let timestamp = std::time::SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_secs();

        let json = format!(
            r#"{{
                "timestamp":{timestamp},
                "hostname":"{hostname}",
                "cpu_percent":{cpu:.1},
                "mem_total_kb":{mem_total},
                "mem_used_kb":{mem_used},
                "uptime_secs":{uptime:.0},
                "load":[{:.2},{:.2},{:.2}]
            }}"#,
            load_at(0),
            load_at(1),
            load_at(2),
        );

        let _ = conn.send_response(
            200,
            Header::new().content_type("application/json"),
            &json.into_bytes(),
        );
    }
}

impl State {
    /// CPU usage since the previous request, using `last_cpu` stored in the
    /// shared state instead of a global `static`.
    fn cpu_percent(&self) -> f64 {
        let Some((total, idle)) = read_cpu_totals() else {
            return 0.0;
        };

        let mut last = self.last_cpu.lock().unwrap();
        let pct = match *last {
            Some((prev_total, prev_idle)) if total > prev_total => {
                let dt = (total - prev_total) as f64;
                let di = idle.saturating_sub(prev_idle) as f64;
                (100.0 * (1.0 - di / dt)).clamp(0.0, 100.0)
            }
            _ => 0.0,
        };
        *last = Some((total, idle));
        pct
    }
}

/// Returns (total, idle) jiffies summed across all CPUs.
fn read_cpu_totals() -> Option<(u64, u64)> {
    let stat = std::fs::read_to_string("/proc/stat").ok()?;
    let line = stat.lines().next()?;
    let fields: Vec<u64> = line
        .split_whitespace()
        .skip(1) // skip the "cpu" label
        .filter_map(|s| s.parse().ok())
        .collect();
    if fields.len() < 5 {
        return None;
    }
    let total: u64 = fields.iter().sum();
    let idle = fields[3] + fields[4]; // idle + iowait
    Some((total, idle))
}

/// Returns (MemTotal, MemAvailable) in kB.
fn read_meminfo() -> (u64, u64) {
    let info = std::fs::read_to_string("/proc/meminfo").unwrap_or_default();
    let grab = |key: &str| {
        info.lines()
            .find(|l| l.starts_with(key))
            .and_then(|l| l.split_whitespace().nth(1)?.parse::<u64>().ok())
            .unwrap_or(0)
    };
    (grab("MemTotal:"), grab("MemAvailable:"))
}
