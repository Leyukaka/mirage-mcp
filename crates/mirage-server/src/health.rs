//! Loopback probe used by the container `HEALTHCHECK`.
//!
//! Distroless has no shell and no wget. The image runs `/usr/local/bin/mirage healthcheck`,
//! which connects to the listen port on the loopback interface and checks the status line.

use std::io::{Read, Write};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, TcpStream};
use std::process::ExitCode;
use std::time::Duration;

/// Probe failure. The status line, when present, is truncated and stripped of controls.
#[derive(Debug)]
pub(crate) enum ProbeError {
    /// TCP connect failed.
    Connect(String),
    /// A socket option failed.
    Socket(String),
    /// The write failed.
    Write(String),
    /// The read failed.
    Read(String),
    /// The status line was not HTTP 200.
    Status(String),
    /// The body did not contain the expected JSON field.
    Body,
}

impl std::fmt::Display for ProbeError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Connect(err) | Self::Socket(err) | Self::Write(err) | Self::Read(err) => {
                formatter.write_str(err)
            }
            Self::Status(line) => write!(formatter, "unexpected status: {line}"),
            Self::Body => formatter.write_str("body did not contain status ok"),
        }
    }
}

pub(crate) fn run_healthcheck(listen: SocketAddr) -> ExitCode {
    match probe(listen) {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("mirage healthcheck: {err}");
            ExitCode::FAILURE
        }
    }
}

pub(crate) fn probe(listen: SocketAddr) -> Result<(), ProbeError> {
    let target = loopback_target(listen);
    let mut stream = TcpStream::connect_timeout(&target, Duration::from_secs(2))
        .map_err(|err| ProbeError::Connect(format!("connect {target}: {err}")))?;
    stream
        .set_read_timeout(Some(Duration::from_secs(2)))
        .map_err(|err| ProbeError::Socket(err.to_string()))?;
    stream
        .set_write_timeout(Some(Duration::from_secs(2)))
        .map_err(|err| ProbeError::Socket(err.to_string()))?;

    let host = match target.ip() {
        IpAddr::V4(ip) => ip.to_string(),
        IpAddr::V6(ip) => format!("[{ip}]"),
    };
    let request = format!(
        "GET /healthz HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\nAccept: application/json\r\n\r\n"
    );
    stream
        .write_all(request.as_bytes())
        .map_err(|err| ProbeError::Write(err.to_string()))?;

    let mut collected = Vec::new();
    let mut buf = [0u8; 1024];
    loop {
        if collected.len() > 4096 {
            break;
        }
        match stream.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => collected.extend_from_slice(&buf[..n]),
            Err(err)
                if err.kind() == std::io::ErrorKind::WouldBlock
                    || err.kind() == std::io::ErrorKind::TimedOut =>
            {
                break;
            }
            Err(err) => return Err(ProbeError::Read(err.to_string())),
        }
    }

    let text = String::from_utf8_lossy(&collected);
    let status = text.split("\r\n").next().unwrap_or("");
    if !status.starts_with("HTTP/1.1 200") && !status.starts_with("HTTP/1.0 200") {
        return Err(ProbeError::Status(sanitize(status)));
    }
    if !text.contains("\"status\":\"ok\"") {
        return Err(ProbeError::Body);
    }
    Ok(())
}

fn loopback_target(listen: SocketAddr) -> SocketAddr {
    match listen.ip() {
        IpAddr::V4(ip) if ip.is_unspecified() => {
            SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), listen.port())
        }
        IpAddr::V6(ip) if ip.is_unspecified() => {
            SocketAddr::new(IpAddr::V6(Ipv6Addr::LOCALHOST), listen.port())
        }
        _ => listen,
    }
}

fn sanitize(status: &str) -> String {
    status
        .chars()
        .map(|ch| if ch.is_control() { '?' } else { ch })
        .take(80)
        .collect()
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    #[test]
    fn unspecified_addresses_probe_loopback() {
        let v4: SocketAddr = "0.0.0.0:8080".parse().unwrap();
        assert_eq!(loopback_target(v4), "127.0.0.1:8080".parse().unwrap());
        let v6: SocketAddr = "[::]:8080".parse().unwrap();
        assert_eq!(loopback_target(v6), "[::1]:8080".parse().unwrap());
        let specific: SocketAddr = "127.0.0.1:9".parse().unwrap();
        assert_eq!(loopback_target(specific), specific);
    }

    #[test]
    fn probe_fails_when_nothing_listens() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        drop(listener);
        assert!(probe(addr).is_err());
    }
}
