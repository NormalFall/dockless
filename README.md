# Dockless

An embedded-first HTTP server and configuration portal built around **`no_std`** and **async**.

> [!WARNING]
> **Early development.** This project is under active development and its APIs may change at any time. Expect breaking changes between commits. Pin a specific revision if you need stability.

## Overview

Dockless is a lightweight, async HTTP server designed for embedded systems. It enables you to serve web interfaces directly from microcontrollers with minimal resource usage, making it ideal for IoT devices, configuration portals, and captive portals.

## Highlights

- **`no_std`** — runs on bare-metal targets with no operating system
- **Async** — built for embedded async runtimes such as [Embassy](https://embassy.dev/)
- **Built on [edge-nal](https://github.com/sysgrok/edge-net)** — powered by `edge-nal`, `edge-http`, and `embedded-io-async`
- **Assets compiled in** — serve HTML, CSS, JS, and images directly from your firmware binary
- **Macro-centric configuration portal** — describe your config as Rust types and let macros generate the pages and API
- **Small footprint** — designed for constrained devices with predictable memory use
- **Authentication support** — pluggable auth with password login and token validation

## Crates

| Crate | Purpose |
| --- | --- |
| [`dockless`](dockless/) | The async HTTP server core |
| [`dockless-macros`](dockless-macros/) | Compile-time asset embedding macros |
| [`nodule-portal`](portal/nodule-portal/) | Configuration portal with generated pages, routes, and auth |
| [`nodule-portal-macros`](portal/nodule-portal-macros/) | Derive macros for the configuration portal |

## Installation

Add the dependencies to your `Cargo.toml`:

```toml
[dependencies]
dockless = { git = "https://github.com/NormalFall/dockless" }
nodule-portal = { git = "https://github.com/NormalFall/dockless" }
```

**Requirements:**
- Embedded async runtime (e.g., Embassy for bare-metal, tokio for std)

### Basic HTTP Server

```rust
use dockless::{
    filemanager::mk_webserver_table,
    router::ApiRouterBuilder,
    rules::{FallbackType, Rule, RuleType},
    Config, Method, Server,
};

// Embed static files from your www directory at compile time
let files = mk_webserver_table!("./www");

// Set up API routes
let router = ApiRouterBuilder::new()
    .route(Method::Get, "/api/hello", HelloHandler);

// Fall back to serving the index for paths that match no file or API route
let config = Config::new().with_rules(const {
    &[Rule::new(
        "*",
        RuleType::Fallback(FallbackType::Serve("/")),
    )]
});

// Run the server
let mut server = Server::<1024>::new();
server.run(acceptor, config, files, router).await;
```

### Configuration Portal

The portal is macro-centric: define plain Rust configuration types, and derives generate the file table, API routes, and form layout.

```rust
use nodule_portal::{ConfigsRoot, auth::NoAuth};

#[derive(ConfigsRoot)]
#[configs_root(state = AppState, auth = NoAuth)]
struct Root {
    wifi: WifiConfig,
    mqtt: MqttConfig,
}

#[derive(Serialize, Deserialize, Clone)]
struct WifiConfig {
    ssid: heapless::String<32>,
    password: heapless::String<64>,
}

#[derive(Serialize, Deserialize, Clone)]
struct MqttConfig {
    broker: heapless::String<128>,
    port: u16,
    username: heapless::String<32>,
    password: heapless::String<64>,
}
```

Authentication is pluggable, and the portal includes password login and token validation for protected config pages.

## Examples

The [`examples/`](examples/) directory contains working demonstrations:

| Example | Description |
| --- | --- |
| `std-config` | Configuration portal demo running on std |
| `std-sysusage` | System usage monitoring demo |
| `esp32-captive-portal` | ESP32 captive portal for WiFi configuration |

Run the std examples with:
```bash
cd examples/std-config
cargo run
```

## Features

### HTTP Server (`dockless`)
- Async request handling
- Static file serving from compiled assets
- API routing with custom handlers
- Wildcard-matched fallback rules (serve a file or redirect; 404 if nothing matches)
- Header management for responses

### Configuration Portal (`nodule-portal`)
- Auto-generated configuration forms
- JSON API for config read/write
- Authentication with token validation
- Status injection for real-time updates
- Heapless data structures for `no_std` compatibility

## Architecture

```
┌─────────────────────────────────────────────────────────┐
│                    Your Application                      │
├─────────────────────────────────────────────────────────┤
│              nodule-portal (Config UI & Auth)            │
├─────────────────────────────────────────────────────────┤
│              dockless (HTTP Server & Router)             │
├─────────────────────────────────────────────────────────┤
│         edge-http / edge-nal / embedded-io-async         │
├─────────────────────────────────────────────────────────┤
│              Embedded Async Runtime (Embassy)            │
└─────────────────────────────────────────────────────────┘
```

## Roadmap

See [`TODO.md`](TODO.md) for the current development roadmap.

## Security

See [`SECURITY.md`](SECURITY.md) for the security policy, known limitations, and deployment best practices.

## License

MIT — see [LICENSE](LICENSE).

## Acknowledgments

- [edge-nal](https://github.com/sysgrok/edge-net) ecosystem for the networking foundation
- [Embassy](https://embassy.dev/) for embedded async runtime
