//! Workstation entry point for the Server OS CLI.

mod api;
mod auth;
mod config;
mod credentials;
mod apps;
mod jobs;
mod logs;
mod services;
mod files;
mod database_services;
mod diagnostics;
mod terminal;
mod fleet;
mod onboarding;
mod cli;
mod dispatch;

pub(crate) use dispatch::{encode_segment, list_servers, print_json, value_string};

#[tokio::main]
async fn main() {
    if let Err(error) = dispatch::run().await {
        eprintln!("error: {error:#}");
        std::process::exit(1);
    }
}
