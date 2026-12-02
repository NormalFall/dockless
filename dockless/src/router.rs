#![allow(async_fn_in_trait)]

use crate::handler::ApiConnection;
pub use edge_http::Method;

pub trait RouteSource<S> {
    async fn dispatch(&self, conn: &mut ApiConnection<'_, '_>, state: &S) -> bool;
}

/// A named request handler. Implement this on a type instead of passing a closure.
pub trait Handler<S> {
    async fn call(&self, conn: &mut ApiConnection<'_, '_>, state: &S);
}

pub struct Route<H, SR> {
    path: &'static str,
    method: Method,
    handler: H,
    next: SR,
}

impl<S, H, SR> RouteSource<S> for Route<H, SR>
where
    H: Handler<S>,
    SR: RouteSource<S>,
{
    async fn dispatch(&self, conn: &mut ApiConnection<'_, '_>, state: &S) -> bool {
        if conn.path() == self.path && conn.method() == self.method {
            self.handler.call(conn, state).await;
            true
        } else {
            self.next.dispatch(conn, state).await
        }
    }
}

pub struct NoRoute;

impl<S> RouteSource<S> for NoRoute {
    async fn dispatch(&self, _conn: &mut ApiConnection<'_, '_>, _state: &S) -> bool {
        false
    }
}

pub struct ApiRouterBuilder<S, R> {
    routes: R,
    state: S,
}

impl ApiRouterBuilder<(), NoRoute> {
    pub const fn new() -> Self {
        Self {
            routes: NoRoute,
            state: (),
        }
    }
}

impl<S, R> ApiRouterBuilder<S, R> {
    pub fn route<H: Handler<S>>(
        self,
        method: Method,
        path: &'static str,
        handler: H,
    ) -> ApiRouterBuilder<S, Route<H, R>> {
        ApiRouterBuilder {
            routes: Route {
                method,
                path,
                handler,
                next: self.routes,
            },
            state: self.state,
        }
    }

    pub fn with_state<NS>(self, state: NS) -> ApiRouterBuilder<NS, R> {
        ApiRouterBuilder {
            routes: self.routes,
            state,
        }
    }
}

impl<S, R: RouteSource<S>> ApiRouterBuilder<S, R> {
    pub(crate) async fn dispatch(&self, conn: &mut ApiConnection<'_, '_>) -> bool {
        self.routes.dispatch(conn, &self.state).await
    }
}
