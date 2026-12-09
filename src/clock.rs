use anyhow::{Context, Result, bail};
use chrono::{DateTime, FixedOffset, NaiveDateTime};
use serde::Serialize;
use std::{
    net::{ToSocketAddrs, UdpSocket},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

#[derive(Clone, Debug, Default, Serialize)]
pub struct Clock {
    pub offset_ms: f64,
    pub ntp_offset_ms: Option<f64>,
    pub server_offset_ms: Option<f64>,
    pub source: String,
    pub synced_at_ms: f64,
}
pub fn now_ms() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs_f64()
        * 1000.0
}
pub fn agent(seconds: u64) -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(seconds)))
        .http_status_as_error(false)
        .build()
        .into()
}
fn ntp(host: &str) -> Result<f64> {
    let addr = (host, 123)
        .to_socket_addrs()?
        .find(|a| a.is_ipv4())
        .context("NTP DNS")?;
    let socket = UdpSocket::bind("0.0.0.0:0")?;
    socket.set_read_timeout(Some(Duration::from_secs(2)))?;
    socket.connect(addr)?;
    let mut request = [0u8; 48];
    request[0] = 0x23;
    let start = now_ms() / 1000.0;
    let ntp_time = start + 2_208_988_800.0;
    request[40..44].copy_from_slice(&(ntp_time.floor() as u32).to_be_bytes());
    request[44..48].copy_from_slice(&((ntp_time.fract() * 4_294_967_296.0) as u32).to_be_bytes());
    socket.send(&request)?;
    let mut response = [0u8; 512];
    let len = socket.recv(&mut response)?;
    let end = now_ms() / 1000.0;
    if len < 48
        || response[0] >> 6 == 3
        || response[0] & 7 != 4
        || response[1] == 0
        || response[24..32] != request[40..48]
    {
        bail!("유효하지 않은 NTP 응답");
    }
    let ts = |offset| {
        let sec = u32::from_be_bytes(response[offset..offset + 4].try_into().unwrap()) as f64;
        let frac = u32::from_be_bytes(response[offset + 4..offset + 8].try_into().unwrap()) as f64;
        sec - 2_208_988_800.0 + frac / 4_294_967_296.0
    };
    Ok(((ts(32) - start) + (ts(40) - end)) * 500.0)
}
pub fn sync() -> Clock {
    let ntp = ntp("time.apple.com")
        .or_else(|_| ntp("time.google.com"))
        .ok();
    let mut samples = vec![];
    let client = agent(4);
    for _ in 0..3 {
        let start = now_ms();
        if let Ok(response) = client.head("https://www.tixr.com/").call() {
            let end = now_ms();
            if let Some(date) = response
                .headers()
                .get("date")
                .and_then(|h| h.to_str().ok())
                .and_then(|h| DateTime::parse_from_rfc2822(h).ok())
            {
                samples.push(date.timestamp_millis() as f64 + 500.0 - (start + end) / 2.0);
            }
        }
    }
    let server = (!samples.is_empty()).then(|| samples.iter().sum::<f64>() / samples.len() as f64);
    Clock {
        offset_ms: ntp.or(server).unwrap_or(0.0),
        ntp_offset_ms: ntp,
        server_offset_ms: server,
        source: if ntp.is_some() {
            "NTP"
        } else if server.is_some() {
            "Tixr Date (±0.5초)"
        } else {
            "로컬 시계 (동기화 실패)"
        }
        .into(),
        synced_at_ms: now_ms(),
    }
}
pub fn target(value: &str, offset_ms: f64) -> Result<f64> {
    if let Some(rel) = value.trim().strip_prefix('+') {
        let seconds: f64 = rel.trim_end_matches('s').parse()?;
        if !seconds.is_finite() || seconds < 0.0 {
            bail!("잘못된 상대 시각");
        }
        return Ok(now_ms() + offset_ms + seconds * 1000.0);
    }
    if let Ok(date) = DateTime::parse_from_rfc3339(value) {
        return Ok(date.timestamp_millis() as f64);
    }
    if let Ok(date) = DateTime::parse_from_str(value, "%Y-%m-%dT%H:%M%:z") {
        return Ok(date.timestamp_millis() as f64);
    }
    let naive = NaiveDateTime::parse_from_str(value, "%Y-%m-%dT%H:%M:%S")
        .context("target_time은 ISO8601 또는 +30 형식이어야 합니다.")?;
    Ok(naive
        .and_local_timezone(FixedOffset::east_opt(9 * 3600).unwrap())
        .single()
        .context("시각 변환 실패")?
        .timestamp_millis() as f64)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn timezones_and_relative_time() {
        assert_eq!(
            target("2026-12-09T17:00:00+09:00", 0.0).unwrap(),
            target("2026-12-09T08:00:00Z", 0.0).unwrap()
        );
        assert_eq!(
            target("2026-12-09T17:00+09:00", 0.0).unwrap(),
            target("2026-12-09T08:00:00Z", 0.0).unwrap()
        );
        assert_eq!(
            target("2026-12-09T17:00:00", 0.0).unwrap(),
            target("2026-12-09T08:00:00Z", 0.0).unwrap()
        );
        assert!((target("+30", 100.0).unwrap() - now_ms() - 30100.0).abs() < 50.0);
        assert!(target("+NaN", 0.0).is_err());
    }
}
