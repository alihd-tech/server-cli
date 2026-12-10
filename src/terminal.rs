use crate::{api::ApiClient, encode_segment, value_string};
use anyhow::{bail, Context as _, Result};
use crossterm::{
    cursor::{Hide, Show},
    event::{
        self, DisableBracketedPaste, EnableBracketedPaste, Event, KeyCode, KeyEvent, KeyEventKind,
        KeyModifiers,
    },
    execute,
    terminal::{self, disable_raw_mode, enable_raw_mode},
};
use serde_json::{json, Value};
use std::{
    io::{self, IsTerminal, Write},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    thread,
    time::Duration,
};
use tokio::{sync::mpsc, time::sleep};

struct RawTerminal;

impl RawTerminal {
    fn enter() -> Result<Self> {
        enable_raw_mode().context("Could not enable terminal raw mode")?;
        let mut stdout = io::stdout();
        if let Err(error) = execute!(stdout, Hide, EnableBracketedPaste) {
            let _ = disable_raw_mode();
            return Err(error).context("Could not prepare terminal display");
        }
        Ok(Self)
    }
}

impl Drop for RawTerminal {
    fn drop(&mut self) {
        let mut stdout = io::stdout();
        let _ = execute!(stdout, Show, DisableBracketedPaste);
        let _ = disable_raw_mode();
        let _ = writeln!(stdout);
        let _ = stdout.flush();
    }
}

pub async fn targets(client: &mut ApiClient) -> Result<Vec<Value>> {
    let mut items = Vec::new();
    let mut page = 1_u64;
    let limit = 100_u64;
    loop {
        let result = client
            .get(&format!("/host/shell/targets?page={page}&limit={limit}"))
            .await?;
        let page_items = result
            .get("items")
            .and_then(Value::as_array)
            .context("The Server OS API returned an invalid terminal target inventory")?;
        let count = page_items.len();
        let total = result
            .get("total")
            .and_then(Value::as_u64)
            .unwrap_or(count as u64);
        items.extend(page_items.iter().cloned());
        if items.len() as u64 >= total || count == 0 {
            break;
        }
        page += 1;
        if page > 1_000 {
            bail!("Terminal target inventory exceeded the CLI pagination safety limit.");
        }
    }
    Ok(items)
}

pub fn print_targets(items: &[Value]) {
    if items.is_empty() {
        println!("No remote terminal targets are available.");
        return;
    }
    let mut table = comfy_table::Table::new();
    table.set_header(vec![
        "SERVER", "HOSTNAME", "ADDRESS", "ONLINE", "TERMINAL", "AGENT",
    ]);
    for item in items {
        table.add_row(vec![
            value_string(item, "name"),
            value_string(item, "hostname"),
            value_string(item, "ipv4"),
            value_string(item, "online"),
            if item.get("terminalAvailable").and_then(Value::as_bool) == Some(true) {
                "available".into()
            } else {
                value_string(item, "terminalReason")
            },
            value_string(item, "agentVersion"),
        ]);
    }
    println!("{table}");
}

pub async fn connect(client: &mut ApiClient, server_id: &str, server_name: &str) -> Result<()> {
    if !io::stdin().is_terminal() || !io::stdout().is_terminal() {
        bail!("Interactive terminal sessions require a real TTY. Run this command directly in a terminal, not through a pipe.");
    }

    let (cols, rows) = terminal::size().unwrap_or((100, 30));
    let session = client
        .post(
            "/host/shell",
            json!({
                "serverId": server_id,
                "cols": cols,
                "rows": rows
            }),
        )
        .await?;
    let session_id = value_string(&session, "id");
    if session_id == "—" {
        bail!("The Server OS API did not return a terminal session ID.");
    }
    if value_string(&session, "target") != "host" {
        let _ = client
            .delete(&format!("/host/shell/{}", encode_segment(&session_id)))
            .await;
        bail!("The remote agent did not open a host-namespace terminal. The session was closed.");
    }
    let initial_input_sequence = match session.get("lastInputSeq").and_then(Value::as_u64) {
        Some(sequence) => sequence,
        None => {
            let _ = client
                .delete(&format!("/host/shell/{}", encode_segment(&session_id)))
                .await;
            bail!("The remote agent does not acknowledge sequenced terminal input. Upgrade the agent before using this CLI terminal.");
        }
    };

    println!("Connecting to {server_name}...");
    let terminal_guard = match RawTerminal::enter() {
        Ok(guard) => guard,
        Err(error) => {
            let _ = client
                .delete(&format!("/host/shell/{}", encode_segment(&session_id)))
                .await;
            return Err(error);
        }
    };
    println!("\r\nConnected. Press Ctrl+] to detach.\r\n");
    let (sender, mut receiver) = mpsc::channel::<Event>(256);
    let running = Arc::new(AtomicBool::new(true));
    let reader_running = Arc::clone(&running);
    let reader = thread::spawn(move || {
        while reader_running.load(Ordering::Relaxed) {
            match event::poll(Duration::from_millis(50)) {
                Ok(true) => match event::read() {
                    Ok(input) => {
                        if sender.blocking_send(input).is_err() {
                            break;
                        }
                    }
                    Err(_) => break,
                },
                Ok(false) => {}
                Err(_) => break,
            }
        }
    });

    let stream_result =
        run_stream(client, &session_id, &mut receiver, initial_input_sequence).await;
    stop_reader(&running, &mut receiver, reader);
    let close_result = client
        .delete(&format!("/host/shell/{}", encode_segment(&session_id)))
        .await;
    drop(terminal_guard);

    if let Err(error) = stream_result {
        let _ = close_result;
        return Err(error);
    }
    close_result.context("The terminal ended, but the API could not confirm session cleanup")?;
    println!("Disconnected from {server_name}.");
    Ok(())
}

fn stop_reader(
    running: &AtomicBool,
    receiver: &mut mpsc::Receiver<Event>,
    reader: thread::JoinHandle<()>,
) {
    running.store(false, Ordering::Relaxed);
    // A full bounded queue can leave the reader inside blocking_send. Closing
    // it wakes the sender before we wait for the thread to finish.
    receiver.close();
    let _ = reader.join();
}

async fn run_stream(
    client: &mut ApiClient,
    session_id: &str,
    receiver: &mut mpsc::Receiver<Event>,
    mut input_sequence: u64,
) -> Result<()> {
    const INPUT_FLUSH_MS: u64 = 8;
    const MAX_INPUT_BATCH_BYTES: usize = 4 * 1024;
    // The agent's replay cursor is the next sequence to receive, not the last
    // sequence already rendered. This prevents duplicate chunks after reconnect.
    let mut next_output_sequence = 0_u64;
    let mut reconnects = 0_u8;
    let mut flush_tick = tokio::time::interval(Duration::from_millis(INPUT_FLUSH_MS));
    flush_tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    flush_tick.tick().await;
    let mut pending_input = String::new();

    'reconnect: loop {
        let endpoint = format!(
            "/host/shell/{}/stream?from={next_output_sequence}",
            encode_segment(session_id)
        );
        let mut response = match client.stream(&endpoint).await {
            Ok(response) => response,
            Err(error) => {
                reconnects = reconnects.saturating_add(1);
                if reconnects > 5 {
                    return Err(error).context("Could not reconnect to the remote terminal stream");
                }
                sleep(Duration::from_millis(250 * u64::from(reconnects))).await;
                continue;
            }
        };
        let mut buffer = Vec::new();
        let mut ended = false;
        let mut disconnected = false;

        loop {
            tokio::select! {
                chunk = response.chunk() => {
                    match chunk {
                        Ok(Some(bytes)) => {
                            reconnects = 0;
                            buffer.extend_from_slice(&bytes);
                            if buffer.len() > 2 * 1024 * 1024 {
                                bail!("Terminal stream frame exceeded the safety limit.");
                            }
                            if consume_frames(&mut buffer, &mut next_output_sequence)? {
                                ended = true;
                                break;
                            }
                        }
                        Ok(None) => {
                            disconnected = true;
                            break;
                        }
                        Err(_) => {
                            disconnected = true;
                            break;
                        }
                    }
                }
                _ = flush_tick.tick(), if !pending_input.is_empty() => {
                    flush_pending_input(client, session_id, &mut pending_input, &mut input_sequence).await?;
                }
                input = receiver.recv() => {
                    match input {
                        Some(Event::Key(key)) if key.kind != KeyEventKind::Release => {
                            if is_detach_key(key) {
                                flush_pending_input(client, session_id, &mut pending_input, &mut input_sequence).await?;
                                break 'reconnect;
                            }
                            if let Some(data) = key_data(key) {
                                append_input_batch(&mut pending_input, &data);
                                if pending_input.len() >= MAX_INPUT_BATCH_BYTES {
                                    flush_pending_input(client, session_id, &mut pending_input, &mut input_sequence).await?;
                                }
                            }
                        }
                        Some(Event::Paste(data)) => {
                            if !data.is_empty() {
                                append_input_batch(&mut pending_input, &data);
                                if pending_input.len() >= MAX_INPUT_BATCH_BYTES {
                                    flush_pending_input(client, session_id, &mut pending_input, &mut input_sequence).await?;
                                }
                            }
                        }
                        Some(Event::Resize(columns, lines)) => {
                            flush_pending_input(client, session_id, &mut pending_input, &mut input_sequence).await?;
                            client.post(&format!(
                                "/host/shell/{}/resize",
                                encode_segment(session_id)
                            ), json!({ "cols": columns, "rows": lines })).await
                                .context("Could not resize remote terminal")?;
                        }
                        Some(_) => {}
                        None => {
                            flush_pending_input(client, session_id, &mut pending_input, &mut input_sequence).await?;
                            break 'reconnect;
                        }
                    }
                }
            }
        }

        if ended {
            break;
        }
        if disconnected {
            reconnects = reconnects.saturating_add(1);
            if reconnects > 5 {
                bail!("The terminal stream disconnected repeatedly. The remote shell is being closed.");
            }
            sleep(Duration::from_millis(250 * u64::from(reconnects))).await;
            continue;
        }
    }

    Ok(())
}

fn append_input_batch(buffer: &mut String, data: &str) {
    buffer.push_str(data);
}

async fn flush_pending_input(
    client: &mut ApiClient,
    session_id: &str,
    pending: &mut String,
    sequence: &mut u64,
) -> Result<()> {
    if pending.is_empty() {
        return Ok(());
    }
    let data = std::mem::take(pending);
    *sequence = (*sequence).saturating_add(1);
    let expected = *sequence;

    // The sequence makes a retry safe even if the first acknowledgement was
    // lost after the agent had already written the bytes to the PTY.
    let mut last_error = None;
    for attempt in 0..3_u32 {
        match client
            .post(
                &format!("/host/shell/{}/input", encode_segment(session_id)),
                json!({ "data": data.clone(), "sequence": expected }),
            )
            .await
        {
            Ok(acknowledgement) => {
                match acknowledgement.get("lastInputSeq").and_then(Value::as_u64) {
                    Some(value) if value == expected => return Ok(()),
                    Some(value) if value > expected => {
                        bail!("Terminal input acknowledgement advanced unexpectedly ({value} > {expected}).");
                    }
                    _ => {
                        last_error = Some(anyhow::anyhow!(
                        "The remote agent did not acknowledge terminal input sequence {expected}."
                    ))
                    }
                }
            }
            Err(error) => last_error = Some(error),
        }
        if attempt < 2 {
            sleep(Duration::from_millis(100 * (1 << attempt))).await;
        }
    }
    Err(last_error.unwrap_or_else(|| anyhow::anyhow!("Terminal input could not be delivered.")))
        .context("Could not send terminal input after safe sequenced retries")
}

fn consume_frames(buffer: &mut Vec<u8>, next_sequence: &mut u64) -> Result<bool> {
    while let Some(position) = buffer.windows(2).position(|window| window == b"\n\n") {
        let frame = buffer.drain(..position + 2).collect::<Vec<_>>();
        let text = String::from_utf8_lossy(&frame);
        let mut event_name = String::new();
        let mut data = String::new();
        for line in text.lines() {
            if let Some(value) = line.strip_prefix("event:") {
                event_name = value.trim().to_owned();
            } else if let Some(value) = line.strip_prefix("data:") {
                if !data.is_empty() {
                    data.push('\n');
                }
                data.push_str(value.trim_start());
            }
        }

        if event_name == "end" {
            return Ok(true);
        }
        if data.is_empty() {
            continue;
        }
        let payload: Value =
            serde_json::from_str(&data).context("The terminal stream returned an invalid event")?;
        if let Some(sequence) = payload.get("seq").and_then(Value::as_u64) {
            *next_sequence = (*next_sequence).max(sequence.saturating_add(1));
        }
        if let Some(output) = payload.get("data").and_then(Value::as_str) {
            io::stdout()
                .write_all(output.as_bytes())
                .context("Could not render terminal output")?;
            io::stdout()
                .flush()
                .context("Could not flush terminal output")?;
        }
    }
    Ok(false)
}

fn is_detach_key(key: KeyEvent) -> bool {
    key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char(']')
}

fn key_data(key: KeyEvent) -> Option<String> {
    let control = key.modifiers.contains(KeyModifiers::CONTROL);
    let alt = key.modifiers.contains(KeyModifiers::ALT);
    let mut data = match key.code {
        KeyCode::Char(character) if control && character.is_ascii() => {
            char::from((character as u8) & 0x1f).to_string()
        }
        KeyCode::Char(character) => character.to_string(),
        KeyCode::Enter => "\r".into(),
        KeyCode::Tab => "\t".into(),
        KeyCode::BackTab => "\u{1b}[Z".into(),
        KeyCode::Backspace => "\u{7f}".into(),
        KeyCode::Esc => "\u{1b}".into(),
        KeyCode::Up => "\u{1b}[A".into(),
        KeyCode::Down => "\u{1b}[B".into(),
        KeyCode::Right => "\u{1b}[C".into(),
        KeyCode::Left => "\u{1b}[D".into(),
        KeyCode::Home => "\u{1b}[H".into(),
        KeyCode::End => "\u{1b}[F".into(),
        KeyCode::Insert => "\u{1b}[2~".into(),
        KeyCode::Delete => "\u{1b}[3~".into(),
        KeyCode::PageUp => "\u{1b}[5~".into(),
        KeyCode::PageDown => "\u{1b}[6~".into(),
        KeyCode::F(1) => "\u{1b}OP".into(),
        KeyCode::F(2) => "\u{1b}OQ".into(),
        KeyCode::F(3) => "\u{1b}OR".into(),
        KeyCode::F(4) => "\u{1b}OS".into(),
        KeyCode::F(number @ 5..=12) => {
            let code = [15, 17, 18, 19, 20, 21, 23, 24][usize::from(number - 5)];
            format!("\u{1b}[{code}~")
        }
        _ => return None,
    };
    if alt && !control {
        data.insert(0, '\u{1b}');
    }
    Some(data)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shutdown_unblocks_a_reader_with_a_full_input_queue() {
        let (sender, mut receiver) = mpsc::channel::<Event>(256);
        for _ in 0..256 {
            sender.try_send(Event::FocusGained).unwrap();
        }
        let running = Arc::new(AtomicBool::new(true));
        let (ready_sender, ready_receiver) = std::sync::mpsc::channel();
        let reader = thread::spawn(move || {
            ready_sender.send(()).unwrap();
            // This cannot complete until shutdown closes the receiver.
            assert!(sender.blocking_send(Event::FocusGained).is_err());
        });
        ready_receiver.recv_timeout(Duration::from_secs(2)).unwrap();
        let stopped = Arc::clone(&running);
        let (done_sender, done_receiver) = std::sync::mpsc::channel();
        let shutdown = thread::spawn(move || {
            stop_reader(&stopped, &mut receiver, reader);
            done_sender.send(()).unwrap();
        });
        // Bound the regression test so a deadlock becomes a test failure.
        done_receiver.recv_timeout(Duration::from_secs(2)).unwrap();
        shutdown.join().unwrap();
        assert!(!running.load(Ordering::Relaxed));
    }

    #[test]
    fn control_bracket_is_the_explicit_detach_key() {
        let key = KeyEvent::new(KeyCode::Char(']'), KeyModifiers::CONTROL);
        assert!(is_detach_key(key));
        let ordinary = KeyEvent::new(KeyCode::Char(']'), KeyModifiers::NONE);
        assert!(!is_detach_key(ordinary));
    }

    #[test]
    fn terminal_key_mapping_preserves_control_and_navigation_keys() {
        assert_eq!(
            key_data(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE)).as_deref(),
            Some("\r")
        );
        assert_eq!(
            key_data(KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL)).as_deref(),
            Some("\u{3}")
        );
        assert_eq!(
            key_data(KeyEvent::new(KeyCode::Up, KeyModifiers::NONE)).as_deref(),
            Some("\u{1b}[A")
        );
    }

    #[test]
    fn function_keys_use_xterm_sequences() {
        for (number, code) in [
            (5, 15),
            (6, 17),
            (7, 18),
            (8, 19),
            (9, 20),
            (10, 21),
            (11, 23),
            (12, 24),
        ] {
            assert_eq!(
                key_data(KeyEvent::new(KeyCode::F(number), KeyModifiers::NONE)),
                Some(format!("\u{1b}[{code}~"))
            );
        }
    }

    #[test]
    fn terminal_input_batching_preserves_exact_key_and_paste_order() {
        let mut batch = String::new();
        append_input_batch(&mut batch, "cd /var/log\r");
        append_input_batch(&mut batch, "sudo -S true\r");
        append_input_batch(&mut batch, "password\r");
        assert_eq!(batch, "cd /var/log\rsudo -S true\rpassword\r");
    }

    #[test]
    fn sse_parser_emits_output_and_tracks_resume_sequence() {
        let mut buffer = b"data: {\"seq\":4,\"data\":\"hello\"}\n\n".to_vec();
        let mut sequence = 0;
        assert!(!consume_frames(&mut buffer, &mut sequence).unwrap());
        assert_eq!(sequence, 5);
        assert!(buffer.is_empty());
    }
}
