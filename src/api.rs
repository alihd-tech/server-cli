//! HTTP transport and session handling for the Server OS control-plane API.

use crate::{
    config::{self, ServerContext},
    credentials::{self, Tokens},
};
use anyhow::{bail, Context as _, Result};
use futures_util::StreamExt;
use reqwest::{Client, Method, Response, StatusCode};
use serde_json::{json, Value};
use std::{
    io::{IsTerminal, Write},
    path::Path,
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use tokio::time::sleep;
use tokio_util::io::ReaderStream;

pub struct ApiClient {
    http: Client,
    api_base: String,
    context_name: String,
    panel_url: String,
    tokens: Option<Tokens>,
    license_snapshot: Option<Value>,
}

impl ApiClient {
    pub fn new(context_name: &str, context: &ServerContext) -> Result<Self> {
        let panel_url = config::normalize_base_url(&context.url)?;
        let api_base = format!("{panel_url}/api/v1");
        let http = Client::builder()
            .timeout(Duration::from_secs(30))
            .redirect(reqwest::redirect::Policy::none())
            .user_agent(concat!("serveros-cli/", env!("CARGO_PKG_VERSION")))
            .build()
            .context("Could not initialize the HTTPS client")?;
        let tokens = credentials::load(context_name, &panel_url)?;

        Ok(Self {
            http,
            api_base,
            context_name: context_name.to_owned(),
            panel_url,
            tokens,
            license_snapshot: None,
        })
    }

    #[cfg(test)]
    pub(crate) fn for_test(panel_url: &str) -> Self {
        Self {
            http: Client::builder()
                .no_proxy()
                .timeout(Duration::from_secs(3))
                .build()
                .unwrap(),
            api_base: format!("{panel_url}/api/v1"),
            context_name: "test".to_owned(),
            panel_url: panel_url.to_owned(),
            tokens: None,
            license_snapshot: None,
        }
    }

    pub fn is_authenticated(&self) -> bool {
        self.tokens.is_some()
    }

    pub fn set_tokens(&mut self, tokens: Tokens) -> Result<()> {
        credentials::store(&self.context_name, &self.panel_url, &tokens)?;
        self.tokens = Some(tokens);
        self.license_snapshot = None;
        Ok(())
    }

    pub fn clear_tokens(&mut self) -> Result<()> {
        credentials::delete(&self.context_name, &self.panel_url)?;
        self.tokens = None;
        self.license_snapshot = None;
        Ok(())
    }

    pub async fn post_public(&self, path: &str, body: Value) -> Result<Value> {
        let response = self.send(Method::POST, path, Some(body), None).await?;
        Self::parse_response(response).await
    }

    pub async fn get(&mut self, path: &str) -> Result<Value> {
        let response = self.request(Method::GET, path, None).await?;
        Ok(Self::response_data(response))
    }

    /// Read the signed license snapshot once per CLI invocation. Several
    /// command paths need the same entitlement check; caching avoids repeated
    /// control-plane round trips without persisting or trusting local claims.
    pub async fn license_snapshot(&mut self) -> Result<Value> {
        if let Some(snapshot) = &self.license_snapshot {
            return Ok(snapshot.clone());
        }
        let snapshot = self.get("/license?summary=1").await?;
        self.license_snapshot = Some(snapshot.clone());
        Ok(snapshot)
    }

    pub async fn post(&mut self, path: &str, body: Value) -> Result<Value> {
        let response = self.request(Method::POST, path, Some(body)).await?;
        Ok(Self::response_data(response))
    }

    pub async fn patch(&mut self, path: &str, body: Value) -> Result<Value> {
        let response = self.request(Method::PATCH, path, Some(body)).await?;
        Ok(Self::response_data(response))
    }

    pub async fn delete(&mut self, path: &str) -> Result<Value> {
        let response = self.request(Method::DELETE, path, None).await?;
        Ok(Self::response_data(response))
    }

    pub async fn delete_with_body(&mut self, path: &str, body: Value) -> Result<Value> {
        let response = self.request(Method::DELETE, path, Some(body)).await?;
        Ok(Self::response_data(response))
    }

    pub async fn stream(&mut self, path: &str) -> Result<Response> {
        let response = self
            .request_response_timeout(Method::GET, path, None, Duration::from_secs(24 * 60 * 60))
            .await?;
        if !response.status().is_success() {
            let _ = Self::parse_response(response).await?;
            bail!("The Server OS API did not open the stream.");
        }
        Ok(response)
    }

    pub async fn upload_file(
        &mut self,
        endpoint: &str,
        local_path: &Path,
        remote_directory: &str,
    ) -> Result<Value> {
        const MAX_UPLOAD_BYTES: u64 = 127 * 1024 * 1024;
        let metadata = std::fs::metadata(local_path)
            .with_context(|| format!("Could not inspect upload file {}", local_path.display()))?;
        if !metadata.is_file() {
            bail!("Only regular files can be uploaded.");
        }
        let size = metadata.len();
        if size > MAX_UPLOAD_BYTES {
            bail!("Remote uploads are limited to 127 MiB per file.");
        }
        let file_name = local_path
            .file_name()
            .context("The local upload path must include a filename")?
            .to_string_lossy()
            .into_owned();
        let progress_enabled = std::io::stderr().is_terminal();
        let progress_name = file_name.clone();

        // Reopen the source for a safe 401 refresh retry. The multipart body is
        // streamed from disk, so a 127 MiB upload never becomes a 127 MiB Vec.
        let build_form = || -> Result<reqwest::multipart::Form> {
            let source = std::fs::File::open(local_path)
                .with_context(|| format!("Could not open upload file {}", local_path.display()))?;
            let file = tokio::fs::File::from_std(source);
            let mut sent = 0_u64;
            let mut reported = 0_u64;
            let name = progress_name.clone();
            let stream = ReaderStream::with_capacity(file, 64 * 1024).map(move |chunk| {
                if let Ok(bytes) = &chunk {
                    sent = sent.saturating_add(bytes.len() as u64);
                    if progress_enabled
                        && (sent.saturating_sub(reported) >= 1024 * 1024 || sent == size)
                    {
                        print_transfer_progress(&format!("Uploading {name}"), sent, Some(size));
                        reported = sent;
                    }
                }
                chunk
            });
            let body = reqwest::Body::wrap_stream(stream);
            let part = reqwest::multipart::Part::stream_with_length(body, size)
                .file_name(file_name.clone());
            Ok(reqwest::multipart::Form::new()
                .text("path", remote_directory.to_owned())
                .part("files", part))
        };

        let response = self.request_multipart(endpoint, build_form).await;
        if progress_enabled {
            eprintln!();
        }
        Self::parse_response(response?).await
    }

    pub async fn download_file(
        &mut self,
        endpoint: &str,
        local_path: &Path,
        overwrite: bool,
    ) -> Result<u64> {
        const MAX_DOWNLOAD_BYTES: u64 = 128 * 1024 * 1024;
        if local_path.exists() && !overwrite {
            bail!(
                "{} already exists. Pass --overwrite to replace it.",
                local_path.display()
            );
        }

        let response = self
            .request_response_timeout(Method::GET, endpoint, None, Duration::from_secs(5 * 60))
            .await?;
        if !response.status().is_success() {
            let _ = Self::parse_response(response).await?;
            bail!("The Server OS API did not return a file.");
        }

        if let Some(length) = response.content_length() {
            if length > MAX_DOWNLOAD_BYTES {
                bail!("Remote downloads are limited to 128 MiB.");
            }
        }

        let parent = local_path
            .parent()
            .filter(|path| !path.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let temporary_path = parent.join(format!(".serveros-download-{nonce}.part"));
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temporary_path)
            .with_context(|| {
                format!(
                    "Could not create temporary download beside {}",
                    local_path.display()
                )
            })?;

        let expected_size = response.content_length();
        let progress_enabled = std::io::stderr().is_terminal();
        let progress_name = local_path
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("file");
        let mut reported = 0_u64;
        let mut response = response;
        let mut total = 0_u64;
        loop {
            let chunk = match response.chunk().await {
                Ok(Some(chunk)) => chunk,
                Ok(None) => break,
                Err(error) => {
                    drop(file);
                    let _ = std::fs::remove_file(&temporary_path);
                    if progress_enabled {
                        eprintln!();
                    }
                    return Err(error).context("File download was interrupted");
                }
            };
            total = total.saturating_add(chunk.len() as u64);
            if total > MAX_DOWNLOAD_BYTES {
                drop(file);
                let _ = std::fs::remove_file(&temporary_path);
                if progress_enabled {
                    eprintln!();
                }
                bail!("Remote downloads are limited to 128 MiB.");
            }
            if let Err(error) = file.write_all(&chunk) {
                drop(file);
                let _ = std::fs::remove_file(&temporary_path);
                if progress_enabled {
                    eprintln!();
                }
                return Err(error)
                    .with_context(|| format!("Could not write {}", local_path.display()));
            }
            if progress_enabled
                && (total.saturating_sub(reported) >= 1024 * 1024 || expected_size == Some(total))
            {
                print_transfer_progress(
                    &format!("Downloading {progress_name}"),
                    total,
                    expected_size,
                );
                reported = total;
            }
        }
        if progress_enabled {
            if reported != total {
                print_transfer_progress(
                    &format!("Downloading {progress_name}"),
                    total,
                    expected_size,
                );
            }
            eprintln!();
        }
        if let Err(error) = file.flush() {
            drop(file);
            let _ = std::fs::remove_file(&temporary_path);
            return Err(error).context("Could not flush downloaded file");
        }
        drop(file);

        if overwrite {
            replace_download(&temporary_path, local_path)?;
        } else {
            let mut destination = match std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(local_path)
            {
                Ok(file) => file,
                Err(error) => {
                    let _ = std::fs::remove_file(&temporary_path);
                    return Err(error).with_context(|| {
                        format!("Could not create local file {}", local_path.display())
                    });
                }
            };
            let mut source = match std::fs::File::open(&temporary_path) {
                Ok(file) => file,
                Err(error) => {
                    drop(destination);
                    let _ = std::fs::remove_file(local_path);
                    let _ = std::fs::remove_file(&temporary_path);
                    return Err(error).context("Could not reopen temporary download");
                }
            };
            if let Err(error) =
                std::io::copy(&mut source, &mut destination).and_then(|_| destination.flush())
            {
                drop(destination);
                let _ = std::fs::remove_file(local_path);
                let _ = std::fs::remove_file(&temporary_path);
                return Err(error)
                    .with_context(|| format!("Could not finalize {}", local_path.display()));
            }
            drop(destination);
            let _ = std::fs::remove_file(&temporary_path);
        }
        Ok(total)
    }

    async fn request(&mut self, method: Method, path: &str, body: Option<Value>) -> Result<Value> {
        let response = self.request_response(method, path, body).await?;
        Self::parse_response(response).await
    }

    async fn request_response(
        &mut self,
        method: Method,
        path: &str,
        body: Option<Value>,
    ) -> Result<Response> {
        self.request_response_timeout(method, path, body, Duration::from_secs(30))
            .await
    }

    async fn request_response_timeout(
        &mut self,
        method: Method,
        path: &str,
        body: Option<Value>,
        timeout: Duration,
    ) -> Result<Response> {
        let access_token = self
            .tokens
            .as_ref()
            .map(|tokens| tokens.access_token.clone());
        let mut response = self
            .send_timeout(
                method.clone(),
                path,
                body.clone(),
                access_token.as_deref(),
                timeout,
            )
            .await?;

        if response.status() == StatusCode::UNAUTHORIZED && self.tokens.is_some() {
            self.refresh().await?;
            let refreshed_access = self
                .tokens
                .as_ref()
                .map(|tokens| tokens.access_token.clone());
            response = self
                .send_timeout(
                    method.clone(),
                    path,
                    body.clone(),
                    refreshed_access.as_deref(),
                    timeout,
                )
                .await?;
        }

        // Retry only idempotent reads. Mutations and terminal input are never
        // replayed automatically because a lost response may follow a commit.
        if method == Method::GET {
            for attempt in 0..2_u32 {
                if !matches!(
                    response.status(),
                    StatusCode::TOO_MANY_REQUESTS
                        | StatusCode::BAD_GATEWAY
                        | StatusCode::SERVICE_UNAVAILABLE
                        | StatusCode::GATEWAY_TIMEOUT
                ) {
                    break;
                }
                let delay = retry_delay(&response, attempt);
                drop(response);
                sleep(delay).await;
                let token = self
                    .tokens
                    .as_ref()
                    .map(|tokens| tokens.access_token.clone());
                response = self
                    .send_timeout(Method::GET, path, body.clone(), token.as_deref(), timeout)
                    .await?;
            }
        }

        Ok(response)
    }

    async fn request_multipart(
        &mut self,
        path: &str,
        build_form: impl Fn() -> Result<reqwest::multipart::Form>,
    ) -> Result<Response> {
        let access_token = self
            .tokens
            .as_ref()
            .map(|tokens| tokens.access_token.clone());
        let response = self
            .send_multipart(path, build_form()?, access_token.as_deref())
            .await?;
        if response.status() == StatusCode::UNAUTHORIZED && self.tokens.is_some() {
            self.refresh().await?;
            let refreshed_access = self
                .tokens
                .as_ref()
                .map(|tokens| tokens.access_token.clone());
            return self
                .send_multipart(path, build_form()?, refreshed_access.as_deref())
                .await;
        }
        Ok(response)
    }

    async fn refresh(&mut self) -> Result<()> {
        let refresh_token = self
            .tokens
            .as_ref()
            .map(|tokens| tokens.refresh_token.clone())
            .context("Your Server OS session has expired. Run serveros auth login.")?;

        let response = self
            .send(
                Method::POST,
                "/auth/refresh-token",
                Some(json!({ "refreshToken": refresh_token })),
                None,
            )
            .await?;
        let payload = Self::parse_response(response).await?;
        let data = payload
            .get("data")
            .cloned()
            .context("The API did not return refreshed session credentials")?;
        let tokens: Tokens = serde_json::from_value(data)
            .context("The API returned an invalid refreshed session")?;
        self.set_tokens(tokens)
    }

    async fn send_multipart(
        &self,
        path: &str,
        form: reqwest::multipart::Form,
        access_token: Option<&str>,
    ) -> Result<Response> {
        let url = format!("{}/{}", self.api_base, path.trim_start_matches('/'));
        let mut request = self.http.post(url).multipart(form);
        if let Some(token) = access_token {
            request = request.bearer_auth(token);
        }
        request
            .timeout(Duration::from_secs(5 * 60))
            .send()
            .await
            .context("Could not reach the Server OS API")
    }

    async fn send(
        &self,
        method: Method,
        path: &str,
        body: Option<Value>,
        access_token: Option<&str>,
    ) -> Result<Response> {
        self.send_timeout(method, path, body, access_token, Duration::from_secs(30))
            .await
    }

    async fn send_timeout(
        &self,
        method: Method,
        path: &str,
        body: Option<Value>,
        access_token: Option<&str>,
        timeout: Duration,
    ) -> Result<Response> {
        let url = format!("{}/{}", self.api_base, path.trim_start_matches('/'));
        let mut request = self.http.request(method, url).timeout(timeout);
        if let Some(token) = access_token {
            request = request.bearer_auth(token);
        }
        if let Some(payload) = body {
            request = request.json(&payload);
        }
        request
            .send()
            .await
            .context("Could not reach the Server OS API")
    }

    async fn parse_response(response: Response) -> Result<Value> {
        let status = response.status();
        let request_id = response
            .headers()
            .get("x-request-id")
            .and_then(|value| value.to_str().ok())
            .map(str::to_owned);
        let body = response
            .text()
            .await
            .context("Could not read the Server OS API response")?;
        let payload = if body.trim().is_empty() {
            json!({})
        } else {
            serde_json::from_str::<Value>(&body).unwrap_or_else(|_| json!({ "message": body }))
        };

        if !status.is_success() {
            let message = payload
                .pointer("/error/message")
                .and_then(Value::as_str)
                .or_else(|| payload.get("message").and_then(Value::as_str))
                .or_else(|| payload.get("error").and_then(Value::as_str))
                .unwrap_or("The API request failed");
            let code = payload
                .pointer("/error/code")
                .and_then(Value::as_str)
                .or_else(|| payload.get("code").and_then(Value::as_str));
            let mut detail = format!(
                "Server OS API returned HTTP {}: {}",
                status.as_u16(),
                message
            );
            if let Some(code) = code {
                detail.push_str(&format!(" [{code}]"));
            }
            if let Some(request_id) = request_id.as_deref() {
                detail.push_str(&format!(" (request ID: {request_id})"));
            }
            if matches!(
                status,
                StatusCode::TOO_MANY_REQUESTS
                    | StatusCode::BAD_GATEWAY
                    | StatusCode::SERVICE_UNAVAILABLE
                    | StatusCode::GATEWAY_TIMEOUT
            ) {
                detail.push_str(
                    " (temporary API failure; safe GET requests are retried automatically)",
                );
            }
            bail!("{detail}");
        }

        Ok(payload)
    }

    fn response_data(payload: Value) -> Value {
        payload.get("data").cloned().unwrap_or(payload)
    }
}

fn print_transfer_progress(label: &str, transferred: u64, total: Option<u64>) {
    let transferred_label = format_bytes(transferred);
    if let Some(total) = total {
        let percent = if total == 0 {
            100
        } else {
            ((transferred as f64 / total as f64) * 100.0).min(100.0) as u8
        };
        eprint!(
            "\r{label}: {transferred_label} / {} ({percent}%)",
            format_bytes(total)
        );
    } else {
        eprint!("\r{label}: {transferred_label}");
    }
    let _ = std::io::stderr().flush();
}

fn format_bytes(bytes: u64) -> String {
    const UNITS: [&str; 4] = ["B", "KiB", "MiB", "GiB"];
    let mut value = bytes as f64;
    let mut unit = 0;
    while value >= 1024.0 && unit < UNITS.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }
    if unit == 0 {
        format!("{bytes} B")
    } else {
        format!("{value:.1} {}", UNITS[unit])
    }
}

fn retry_delay(response: &Response, attempt: u32) -> Duration {
    if let Some(seconds) = response
        .headers()
        .get(reqwest::header::RETRY_AFTER)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.parse::<u64>().ok())
    {
        return Duration::from_secs(seconds.min(5));
    }
    Duration::from_millis(250_u64.saturating_mul(2_u64.saturating_pow(attempt)))
}

// A failed replacement must preserve the existing destination. Never unlink it
// as a fallback: a second rename can fail too and destroy the original file.
fn replace_download(temporary_path: &Path, local_path: &Path) -> Result<()> {
    std::fs::rename(temporary_path, local_path)
        .inspect_err(|_| {
            let _ = std::fs::remove_file(temporary_path);
        })
        .with_context(|| format!("Could not replace {}", local_path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn transfer_byte_formatting_is_compact_and_consistent() {
        assert_eq!(format_bytes(0), "0 B");
        assert_eq!(format_bytes(1024), "1.0 KiB");
        assert_eq!(format_bytes(1024 * 1024), "1.0 MiB");
    }

    #[test]
    fn failed_download_replacement_preserves_existing_file() {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let directory = std::env::temp_dir().join(format!(
            "serveros-download-test-{}-{nonce}",
            std::process::id()
        ));
        std::fs::create_dir(&directory).unwrap();
        let destination = directory.join("existing.txt");
        std::fs::write(&destination, b"original contents").unwrap();

        let result = replace_download(&directory.join("missing.part"), &destination);
        let contents = std::fs::read(&destination);
        std::fs::remove_dir_all(&directory).unwrap();
        assert!(result.is_err());
        assert_eq!(contents.unwrap(), b"original contents");
    }
}
