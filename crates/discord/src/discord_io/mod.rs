//! The wire to Discord: the gateway's websocket and the rest api's client.
mod gateway;
pub use gateway::*;
mod http;
pub use http::*;
