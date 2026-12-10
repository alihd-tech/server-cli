//! Workstation entry point for the Server OS CLI.

mod api;
mod apps;
mod auth;
mod cli;
mod config;
mod credentials;
mod database_services;
mod diagnostics;
mod dispatch;
mod files;
mod fleet;
mod jobs;
mod logs;
mod onboarding;
mod services;
mod terminal;

pub(crate) use dispatch::{encode_segment, list_servers, print_json, value_string};

#[tokio::main]
async fn main() {
    if let Err(error) = dispatch::run().await {
        eprintln!("error: {error:#}");
        std::process::exit(1);
    }
}
