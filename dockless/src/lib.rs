#![no_std]

pub mod filemanager;
mod handler;
pub mod router;
pub mod rules;

pub use crate::handler::{ApiConnection, Header, MAX_HEADERS};
use crate::{handler::HttpHandler, rules::Rule};

pub use edge_http::Method;
use edge_http::io::server::DefaultServer;

pub struct Server<const B: usize = 1024> {
    httpserver: DefaultServer,
}

impl<const B: usize> Server<B> {
    pub fn new() -> Self {
        Self {
            httpserver: DefaultServer::new(),
        }
    }

    pub async fn run<A, S, R>(
        &mut self,
        acceptor: A,
        config: Config,
        file_table: filemanager::FileTable,
        api_router: crate::router::ApiRouterBuilder<S, R>,
    ) where
        A: edge_nal::TcpAccept,
        R: crate::router::RouteSource<S>,
    {
        let timeout_acceptor = edge_nal::WithTimeout::new(10_000, acceptor);

        let handler = HttpHandler::new(config, api_router, file_table);

        let _ = self.httpserver.run(None, timeout_acceptor, handler).await;
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Config {
    pub(crate) rules: &'static [Rule],
}

impl Default for Config {
    fn default() -> Self {
        Self { rules: &[] }
    }
}

impl Config {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_rules(mut self, rules: &'static [Rule]) -> Self {
        self.rules = rules;
        self
    }
}
