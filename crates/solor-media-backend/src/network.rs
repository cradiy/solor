//! HTTP(S) byte streams for native media backends.
use anyhow::{Result, ensure};
use solor_media_core::{MediaOpenCancellation, MediaRequest, Url};
use std::{
    io::{self, Read, Seek, SeekFrom},
    sync::{Arc, Mutex},
    time::Duration,
};

/// A streaming HTTP(S) response that supports seeking when the server honors byte ranges.
pub struct HttpReader {
    agent: ureq::Agent,
    source: MediaRequest,
    body: ureq::BodyReader<'static>,
    validator: Option<String>,
    position: u64,
    end: Option<u64>,
    length: Option<u64>,
    seekable: bool,
    pub(crate) cancel: Option<Arc<MediaOpenCancellation>>,
    pub(crate) failure: Arc<Mutex<Option<String>>>,
}

impl HttpReader {
    /// Opens a media URL for blocking reads.
    pub fn open(url: &Url) -> Result<Self> {
        Self::open_request(&MediaRequest::new(url.clone()))
    }

    /// Opens a media request, reusing its headers for subsequent byte ranges.
    pub fn open_request(source: &MediaRequest) -> Result<Self> {
        Self::open_with_agent(source, Self::agent())
    }

    pub(crate) fn agent() -> ureq::Agent {
        let timeout = Some(Duration::from_secs(10));
        ureq::Agent::config_builder()
            .timeout_connect(timeout)
            .timeout_resolve(timeout)
            .timeout_recv_response(timeout)
            .timeout_per_read(timeout)
            .build()
            .into()
    }

    pub(crate) fn open_with_agent(source: &MediaRequest, agent: ureq::Agent) -> Result<Self> {
        ensure!(
            matches!(source.url().scheme(), "http" | "https"),
            "expected an HTTP(S) URL"
        );
        let response = get_range(&agent, source, 0, None)?;
        let (end, length, seekable) = match response.status().as_u16() {
            200 => {
                let length = response
                    .headers()
                    .get("Content-Length")
                    .map(|h| h.to_str()?.parse::<u64>().map_err(anyhow::Error::from))
                    .transpose()?;
                (length, length, false)
            }
            206 => {
                let (end, total) = range(&response, 0)?;
                (Some(end), Some(total), true)
            }
            status => anyhow::bail!("unexpected HTTP status {status}"),
        };
        let headers = response.headers();
        let validator = headers
            .get("ETag")
            .and_then(|h| h.to_str().ok())
            .filter(|v| !v.starts_with("W/"))
            .or_else(|| headers.get("Last-Modified").and_then(|h| h.to_str().ok()))
            .map(str::to_owned);
        Ok(Self {
            agent,
            source: source.clone(),
            body: response.into_body().into_reader(),
            validator,
            position: 0,
            end,
            length,
            seekable,
            cancel: None,
            failure: Default::default(),
        })
    }

    /// Whether the server confirmed support for byte-range requests.
    pub fn is_seekable(&self) -> bool {
        self.seekable
    }

    /// The total resource length in bytes when supplied by the server.
    pub fn byte_len(&self) -> Option<u64> {
        self.length
    }

    fn check_cancelled(&self) -> io::Result<()> {
        if self
            .cancel
            .as_ref()
            .is_some_and(|token| token.is_cancelled())
        {
            return Err(io::Error::other("media request cancelled"));
        }
        Ok(())
    }

    fn reopen(&mut self, position: u64) -> Result<()> {
        self.check_cancelled()?;
        let response = get_range(
            &self.agent,
            &self.source,
            position,
            self.validator.as_deref(),
        )?;
        let (end, length) = range(&response, position)?;
        ensure!(Some(length) == self.length, "media resource length changed");
        self.body = response.into_body().into_reader();
        self.position = position;
        self.end = Some(end);
        Ok(())
    }

    fn read_body(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if buf.is_empty() || self.length.is_some_and(|len| self.position >= len) {
            return Ok(0);
        }
        if self.end == Some(self.position) {
            self.reopen(self.position).map_err(io::Error::other)?;
        }
        let limit = self.end.map_or(buf.len(), |end| {
            (end - self.position).min(buf.len() as u64) as usize
        });
        let n = self.body.read(&mut buf[..limit])?;
        if n == 0 && self.end.is_some() {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        self.position += n as u64;
        Ok(n)
    }
}

fn get_range(
    agent: &ureq::Agent,
    source: &MediaRequest,
    position: u64,
    validator: Option<&str>,
) -> Result<ureq::http::Response<ureq::Body>> {
    let mut url = source.url().clone();
    let mut send_headers = true;
    for _ in 0..=agent.config().max_redirects() {
        let mut request = agent
            .get(url.as_str())
            .header("Accept-Encoding", "identity")
            .header("Range", format!("bytes={position}-"));
        if let Some(tag) = validator {
            request = request.header("If-Range", tag);
        }
        if source.headers().is_empty() {
            return Ok(request.call()?);
        }
        for (name, value) in source.headers() {
            if send_headers || name == "user-agent" {
                request = request.header(name.as_str(), value.as_str());
            }
        }
        let response = request.config().max_redirects(0).build().call()?;
        if !matches!(response.status().as_u16(), 301 | 302 | 303 | 307 | 308) {
            return Ok(response);
        }
        let location = response
            .headers()
            .get("Location")
            .ok_or_else(|| anyhow::anyhow!("media redirect has no location"))?
            .to_str()?;
        let next = url.join(location)?;
        ensure!(
            matches!(next.scheme(), "http" | "https"),
            "expected an HTTP(S) redirect"
        );
        send_headers &= next.origin() == url.origin();
        url = next;
    }
    anyhow::bail!("too many media redirects")
}

fn range(response: &ureq::http::Response<ureq::Body>, position: u64) -> Result<(u64, u64)> {
    ensure!(
        response.status() == 206,
        "server did not honor the byte range request"
    );
    let value = response
        .headers()
        .get("Content-Range")
        .and_then(|h| h.to_str().ok())
        .and_then(|s| s.strip_prefix("bytes "))
        .and_then(|s| s.split_once('/'));
    let Some((span, total)) = value else {
        anyhow::bail!("invalid Content-Range")
    };
    let (start, end) = span
        .split_once('-')
        .ok_or_else(|| anyhow::anyhow!("invalid byte range"))?;
    let (start, end, total) = (
        start.parse::<u64>()?,
        end.parse::<u64>()?,
        total.parse::<u64>()?,
    );
    ensure!(
        start == position && start <= end && end < total,
        "unexpected byte range"
    );
    Ok((end + 1, total))
}

impl Read for HttpReader {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.check_cancelled()?;
        let result = self.read_body(buf);
        if let Err(error) = &result {
            *self.failure.lock().unwrap() = Some(error.to_string());
        }
        result
    }
}

impl Seek for HttpReader {
    fn seek(&mut self, from: SeekFrom) -> io::Result<u64> {
        let position = match from {
            SeekFrom::Start(n) => Some(n),
            SeekFrom::Current(n) => self.position.checked_add_signed(n),
            SeekFrom::End(n) => self.length.and_then(|len| len.checked_add_signed(n)),
        }
        .ok_or(io::ErrorKind::InvalidInput)?;
        if position != self.position {
            if !self.seekable {
                return Err(io::ErrorKind::Unsupported.into());
            }
            if self.length.is_some_and(|len| position >= len) {
                self.position = position;
            } else {
                self.reopen(position).map_err(io::Error::other)?;
            }
        }
        Ok(position)
    }
}
