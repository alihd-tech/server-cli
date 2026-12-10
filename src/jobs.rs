use crate::{api::ApiClient, encode_segment, print_json, value_string};
use anyhow::{bail, Context as _, Result};
use comfy_table::Table;
use serde_json::{json, Value};
use std::time::{Duration, Instant};
use tokio::time::sleep;

const TERMINAL_STATES: [&str; 3] = ["succeeded", "failed", "cancelled"];

pub async fn list(client: &mut ApiClient, limit: u16) -> Result<Vec<Value>> {
    let limit = limit.clamp(1, 100);
    let response = client.get(&format!("/jobs?limit={limit}")).await?;
    response
        .as_array()
        .cloned()
        .context("The Server OS API returned an invalid operation list")
}

pub async fn show(client: &mut ApiClient, job_id: &str) -> Result<Value> {
    client
        .get(&format!("/jobs/{}", encode_segment(job_id)))
        .await
}

pub async fn events(client: &mut ApiClient, job_id: &str, after: u64) -> Result<Vec<Value>> {
    let response = client
        .get(&format!(
            "/jobs/{}/events?after={after}",
            encode_segment(job_id)
        ))
        .await?;
    response
        .as_array()
        .cloned()
        .context("The Server OS API returned an invalid operation event list")
}

pub async fn cancel(client: &mut ApiClient, job_id: &str) -> Result<Value> {
    client
        .delete(&format!("/jobs/{}", encode_segment(job_id)))
        .await
}

pub async fn watch(
    client: &mut ApiClient,
    job_id: &str,
    max_interval_seconds: u8,
    timeout_seconds: u32,
    json_output: bool,
) -> Result<()> {
    let started = Instant::now();
    let max_interval = Duration::from_secs(u64::from(max_interval_seconds.clamp(1, 30)));
    let mut poll_interval = Duration::from_millis(500).min(max_interval);
    let mut after = 0_u64;
    let mut collected = Vec::new();
    let mut previous_status: Option<String> = None;

    loop {
        // Observe status before reading events. If this snapshot is terminal,
        // its final events must still be fetched before reporting completion.
        let job = show(client, job_id).await?;
        let status = value_string(&job, "status");
        let mut received_events = false;
        loop {
            let new_events = events(client, job_id, after).await?;
            // The API returns at most 500 events per page. Drain full pages before
            // reporting completion, otherwise a fast operation can hide its tail.
            let more_event_pages = new_events.len() == 500;
            let page_cursor = after;
            received_events |= !new_events.is_empty();
            for event in new_events {
                let id = event.get("id").and_then(Value::as_u64).unwrap_or(after);
                if id > after {
                    after = id;
                }
                if !json_output {
                    let level = value_string(&event, "level").to_uppercase();
                    let created = value_string(&event, "created_at");
                    let message = value_string(&event, "message");
                    println!("[{level}] {created} {message}");
                } else {
                    collected.push(event);
                    if collected.len() > 10_000 {
                        bail!("Operation produced more than 10,000 events. Use 'serveros jobs events' to inspect it in pages.");
                    }
                }
            }

            if more_event_pages {
                if after == page_cursor {
                    bail!("The operation event page did not advance its cursor. Use 'serveros jobs events' to inspect the event stream.");
                }
            } else {
                break;
            }
        }

        let status_changed = previous_status
            .as_deref()
            .is_some_and(|previous| previous != status);
        if previous_status.as_deref() != Some(status.as_str()) && !json_output {
            println!("Operation status: {status}");
        }

        if is_terminal(&status) {
            if json_output {
                print_json(&json!({ "job": job, "events": collected, "timedOut": false }));
            } else {
                println!("Operation finished: {status}");
                print_job_details(&job);
            }
            if status != "succeeded" {
                bail!("Operation {job_id} finished with status {status}.");
            }
            return Ok(());
        }

        if timeout_seconds > 0
            && started.elapsed() >= Duration::from_secs(u64::from(timeout_seconds))
        {
            if json_output {
                print_json(&json!({ "job": job, "events": collected, "timedOut": true }));
            } else {
                println!("Watch timed out. Operation is still {status}.");
                print_job_details(&job);
            }
            bail!("Timed out while waiting for operation {job_id}. The operation may still be running.");
        }

        poll_interval = next_poll_interval(
            poll_interval,
            max_interval,
            received_events || status_changed,
        );
        previous_status = Some(status);
        sleep(poll_interval).await;
    }
}

/// Back off while an operation is quiet, but return to a quick cadence as soon
/// as new events or a status transition indicate progress.
fn next_poll_interval(current: Duration, maximum: Duration, activity: bool) -> Duration {
    if activity {
        Duration::from_millis(500).min(maximum)
    } else {
        current.checked_mul(2).unwrap_or(maximum).min(maximum)
    }
}

pub fn print_table(items: &[Value]) {
    if items.is_empty() {
        println!("No visible operations found.");
        return;
    }

    let mut table = Table::new();
    table.set_header(vec!["ID", "STATUS", "CAPABILITY", "SERVER", "CREATED"]);
    for job in items {
        table.add_row(vec![
            value_string(job, "id"),
            value_string(job, "status"),
            value_string(job, "capability"),
            value_string(job, "server_id"),
            value_string(job, "created_at"),
        ]);
    }
    println!("{table}");
}

pub fn print_job_details(job: &Value) {
    for (label, key) in [
        ("ID", "id"),
        ("Status", "status"),
        ("Capability", "capability"),
        ("Server", "server_id"),
        ("Requested by", "requested_by"),
        ("Attempts", "attempts"),
        ("Created", "created_at"),
        ("Started", "started_at"),
        ("Finished", "finished_at"),
    ] {
        println!("{label:<18} {}", value_string(job, key));
    }
    let error = value_string(job, "error");
    if error != "—" {
        println!("Error: {error}");
    }
}

pub fn print_events(items: &[Value]) {
    if items.is_empty() {
        println!("No operation events found.");
        return;
    }

    let mut table = Table::new();
    table.set_header(vec!["#", "TIME", "LEVEL", "EVENT", "MESSAGE"]);
    for event in items {
        table.add_row(vec![
            value_string(event, "id"),
            value_string(event, "created_at"),
            value_string(event, "level"),
            value_string(event, "event"),
            value_string(event, "message"),
        ]);
    }
    println!("{table}");
}

pub fn is_terminal(status: &str) -> bool {
    TERMINAL_STATES.contains(&status)
}

#[cfg(test)]
mod tests {
    use super::*;

    use std::{
        io::{Read, Write},
        net::TcpListener,
        thread,
    };

    // Real HTTP responses exercise request ordering and event cursors without
    // accessing a panel, the OS keyring, or persistent credentials.
    fn mock_api(responses: Vec<(String, Value)>) -> (ApiClient, thread::JoinHandle<()>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        listener.set_nonblocking(true).unwrap();
        let worker = thread::spawn(move || {
            for (path, data) in responses {
                let deadline = Instant::now() + Duration::from_secs(5);
                let mut socket = loop {
                    match listener.accept() {
                        Ok((socket, _)) => break socket,
                        Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                            assert!(Instant::now() < deadline, "Missing API request: {path}");
                            thread::sleep(Duration::from_millis(5));
                        }
                        Err(error) => panic!("Mock API accept failed: {error}"),
                    }
                };
                // Accepted sockets may inherit the listener's non-blocking mode on Windows.
                // This fixture expects blocking reads with a bounded timeout.
                socket.set_nonblocking(false).unwrap();
                socket
                    .set_read_timeout(Some(Duration::from_secs(3)))
                    .unwrap();
                let mut request = Vec::new();
                while !request.windows(4).any(|bytes| bytes == b"\r\n\r\n") {
                    let mut buffer = [0_u8; 1024];
                    let count = socket.read(&mut buffer).unwrap();
                    assert!(count > 0, "Incomplete HTTP request");
                    request.extend_from_slice(&buffer[..count]);
                    assert!(request.len() <= 8192, "HTTP request exceeded fixture limit");
                }
                let request = String::from_utf8(request).unwrap();
                assert_eq!(
                    request.lines().next().unwrap(),
                    format!("GET /api/v1{path} HTTP/1.1")
                );
                let body = json!({ "data": data }).to_string();
                write!(socket, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}", body.len(), body).unwrap();
            }
        });
        (ApiClient::for_test(&format!("http://{address}")), worker)
    }

    #[tokio::test]
    async fn unsuccessful_operations_return_errors_after_reading_final_events() {
        for status in ["failed", "cancelled"] {
            for json_output in [false, true] {
                let (mut client, worker) = mock_api(vec![
                    (
                        "/jobs/test%2Djob".into(),
                        json!({ "id": "test-job", "status": status }),
                    ),
                    (
                        "/jobs/test%2Djob/events?after=0".into(),
                        json!([
                            { "id": 1, "message": "Final failure details", "level": "error" }
                        ]),
                    ),
                ]);
                let result = watch(&mut client, "test-job", 1, 5, json_output).await;
                worker.join().unwrap();
                assert!(result.unwrap_err().to_string().contains(status));
            }
        }
    }

    #[tokio::test]
    async fn completion_reads_and_drains_events_after_observing_terminal_status() {
        let full_page = (1..=500)
            .map(|id| json!({ "id": id, "message": "Progress" }))
            .collect::<Vec<_>>();
        let (mut client, worker) = mock_api(vec![
            (
                "/jobs/test%2Djob".into(),
                json!({ "id": "test-job", "status": "running" }),
            ),
            ("/jobs/test%2Djob/events?after=0".into(), json!([])),
            // The operation completes between polls. Its final events must
            // be read after this snapshot, including the partially full tail.
            (
                "/jobs/test%2Djob".into(),
                json!({ "id": "test-job", "status": "succeeded" }),
            ),
            ("/jobs/test%2Djob/events?after=0".into(), json!(full_page)),
            (
                "/jobs/test%2Djob/events?after=500".into(),
                json!([{ "id": 501, "message": "Finished" }]),
            ),
        ]);
        let result = watch(&mut client, "test-job", 1, 5, true).await;
        worker.join().unwrap();
        result.unwrap();
    }

    #[test]
    fn job_polling_backs_off_when_idle_and_resets_on_activity() {
        let maximum = Duration::from_secs(5);
        assert_eq!(
            next_poll_interval(Duration::from_millis(500), maximum, false),
            Duration::from_secs(1)
        );
        assert_eq!(
            next_poll_interval(Duration::from_secs(4), maximum, false),
            maximum
        );
        assert_eq!(
            next_poll_interval(Duration::from_secs(4), maximum, true),
            Duration::from_millis(500)
        );
    }

    #[test]
    fn only_final_operation_states_are_terminal() {
        assert!(is_terminal("succeeded"));
        assert!(is_terminal("failed"));
        assert!(is_terminal("cancelled"));
        assert!(!is_terminal("queued"));
        assert!(!is_terminal("running"));
    }
}
