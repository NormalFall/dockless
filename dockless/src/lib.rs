#![no_std]

use edge_http::io::server::DefaultServer;

use crate::handler::HttpHandler;
pub mod filemanager;
mod handler;
pub mod router;

pub use crate::handler::{ApiConnection, Header, MAX_HEADERS};
pub use edge_http::Method;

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
    pub(crate) file_not_found_behavior: FileNotFoundBehavior,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            file_not_found_behavior: Default::default(),
        }
    }
}

impl Config {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_file_not_found_behavior(mut self, behavior: FileNotFoundBehavior) -> Self {
        self.file_not_found_behavior = behavior;
        self
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub enum FileNotFoundBehavior {
    #[default]
    Nothing,
    ServeFile(&'static str),
    Redirect(&'static str),
}
