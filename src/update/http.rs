use super::Fetch;
use crate::i18n::{Locale, LocalizedText};
use anyhow::{Context, Result, bail, ensure};
use nsh_engine::{FetchEvent, HttpRequest, Network};
use std::{
    io::Write,
    sync::mpsc::{Receiver, RecvTimeoutError, sync_channel},
    time::{Duration, Instant},
};
use url::Url;

#[cfg(test)]
mod tests;

pub(super) struct Http;

impl Fetch for Http {
    fn get(&self, address: &str, output: &mut dyn Write, limit: u64) -> Result<u32> {
        let seconds = if limit <= 1024 * 1024 { 45 } else { 600 };
        get_with(
            nsh_engine::net::network().as_ref(),
            address,
            output,
            limit,
            Instant::now() + Duration::from_secs(seconds),
        )
    }
}

fn get_with(
    network: &dyn Network,
    address: &str,
    output: &mut dyn Write,
    limit: u64,
    deadline: Instant,
) -> Result<u32> {
    let mut url = Url::parse(address)?;
    for _ in 0..=20 {
        ensure!(
            url.scheme() == "https" && url.username().is_empty() && url.password().is_none(),
            LocalizedText::new(Locale::https_required)
        );
        let mut request = HttpRequest::get(url.as_str())
            .header("User-Agent", concat!("Githly/", env!("CARGO_PKG_VERSION")))
            .header("Accept", "application/octet-stream")
            .header("Accept-Encoding", "identity");
        request.follow_redirects = false;
        // Bound unread chunks while the download worker hashes and writes to disk.
        let (tx, rx) = sync_channel(1);
        let task = network.fetch(
            request,
            Box::new(move |event| {
                let _ = tx.send(event);
            }),
        );
        let result = receive(rx, output, limit, deadline);
        task.cancel();
        match result? {
            Response::Status(status) => return Ok(u32::from(status)),
            Response::Redirect(location) => url = url.join(location.trim())?,
        }
    }
    bail!(LocalizedText::new(Locale::too_many_redirects))
}

enum Response {
    Status(u16),
    Redirect(String),
}

fn receive(
    events: Receiver<FetchEvent>,
    output: &mut dyn Write,
    limit: u64,
    deadline: Instant,
) -> Result<Response> {
    let mut expected = None;
    let mut received = 0;
    loop {
        let remaining = deadline
            .checked_duration_since(Instant::now())
            .with_context(|| LocalizedText::new(Locale::request_timeout))?;
        let timeout = remaining.min(Duration::from_secs(20));
        let event = events.recv_timeout(timeout).map_err(|e| match e {
            RecvTimeoutError::Timeout => LocalizedText::new(Locale::request_timeout),
            RecvTimeoutError::Disconnected => LocalizedText::new(Locale::incomplete_response),
        })?;
        match event {
            FetchEvent::Head(head) => {
                let header = |name| {
                    head.headers
                        .iter()
                        .find(|(k, _)| k.eq_ignore_ascii_case(name))
                        .map(|(_, v)| v)
                };
                if matches!(head.status, 301 | 302 | 303 | 307 | 308)
                    && let Some(location) = header("location")
                {
                    return Ok(Response::Redirect(location.clone()));
                }
                if head.status != 200 {
                    return Ok(Response::Status(head.status));
                }
                expected = header("content-length")
                    .map(|value| value.trim().parse::<u64>())
                    .transpose()?;
                ensure!(
                    expected.is_none_or(|len| len <= limit),
                    LocalizedText::new(Locale::update_size_limit)
                );
            }
            FetchEvent::Data(bytes) => {
                received += bytes.len() as u64;
                ensure!(
                    received <= limit,
                    LocalizedText::new(Locale::update_size_limit)
                );
                output.write_all(&bytes)?;
            }
            FetchEvent::End => {
                ensure!(
                    expected.is_none_or(|len| len == received),
                    LocalizedText::new(Locale::incomplete_response)
                );
                return Ok(Response::Status(200));
            }
            FetchEvent::Failed(error) => bail!(LocalizedText::new(|l| l.request_failed(&error))),
            FetchEvent::BodyWanted => {}
        }
    }
}
