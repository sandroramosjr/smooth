//! Fork-specific lightweight internet reachability probe so the taskbar network icon reacts
//! quickly when Ethernet/Wi-Fi loses or regains upstream internet even while Windows NCSI lags.
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, TcpStream};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;
use windows::Win32::System::Registry::HKEY_CURRENT_USER;

/// Connectivity level reported by Windows NCSI (`NetworkInformation`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NcsiState {
    None,
    Local,
    Constrained,
    Internet,
}

/// Resolve whether the taskbar should treat the connection as online.
///
/// - No active connection profile or a captive portal (`Constrained`) is always offline.
/// - When a system HTTP proxy is configured, direct TCP probes may be blocked by policy, so NCSI
///   remains authoritative.
/// - Otherwise a completed TCP reachability probe overrides stale NCSI state (falling back to NCSI
///   until the first probe completes).
pub fn resolve_online(has_profile: bool, ncsi: NcsiState, proxy: bool, probe: Option<bool>) -> bool {
    if !has_profile || ncsi == NcsiState::Constrained {
        return false;
    }
    if proxy {
        return ncsi == NcsiState::Internet;
    }
    probe.unwrap_or(ncsi == NcsiState::Internet)
}

/// How long to wait before the next background connectivity check.
pub fn poll_interval(has_profile: bool, online: bool, idle_secs: u32) -> Duration {
    if idle_secs >= 300 {
        Duration::from_secs(60)
    } else if !has_profile {
        Duration::from_secs(15)
    } else if !online {
        Duration::from_secs(5)
    } else {
        Duration::from_secs(10)
    }
}

/// Whether Windows has a manual proxy or PAC auto-config script enabled for the current user.
pub fn system_proxy_enabled() -> bool {
    const PATH: &str = r"Software\Microsoft\Windows\CurrentVersion\Internet Settings";
    crate::util::reg_u32(HKEY_CURRENT_USER, PATH, "ProxyEnable") == Some(1) || crate::util::reg_text(HKEY_CURRENT_USER, PATH, "AutoConfigURL").is_some_and(|s| !s.trim().is_empty())
}

/// Probe internet reachability using short TCP handshakes against independent global anycast
/// endpoints (no DNS lookup, no HTTP/TLS payload). Succeeds on the first reachable endpoint.
pub fn probe_internet() -> bool {
    const TARGETS: [(SocketAddr, u64); 4] = [
        (SocketAddr::new(IpAddr::V4(Ipv4Addr::new(1, 1, 1, 1)), 443), 1500),
        (SocketAddr::new(IpAddr::V4(Ipv4Addr::new(8, 8, 8, 8)), 443), 1500),
        (SocketAddr::new(IpAddr::V4(Ipv4Addr::new(1, 1, 1, 1)), 53), 1000),
        (SocketAddr::new(IpAddr::V6(Ipv6Addr::new(0x2606, 0x4700, 0x4700, 0, 0, 0, 0, 0x1111)), 443), 1000),
    ];
    for (addr, ms) in TARGETS {
        if TcpStream::connect_timeout(&addr, Duration::from_millis(ms)).is_ok() {
            return true;
        }
    }
    false
}

#[derive(Default)]
struct State {
    has_profile: bool,
    online: bool,
    seq: u64,
}

/// Background connectivity prober that never blocks the `network` command thread.
pub struct Prober {
    shared: Arc<(Mutex<State>, Condvar)>,
}

impl Prober {
    pub fn start(emit: impl Fn(Option<bool>) -> bool + Send + 'static) -> Self {
        let shared = Arc::new((Mutex::new(State::default()), Condvar::new()));
        let bg = shared.clone();
        crate::util::thread("net-probe", move || {
            let (lock, cvar) = &*bg;
            let mut seen = 0u64;
            loop {
                let (has_profile, do_probe) = {
                    let mut st = lock.lock().unwrap_or_else(|e| e.into_inner());
                    if st.seq == seen {
                        let wait = poll_interval(st.has_profile, st.online, crate::util::idle_seconds());
                        let (guard, _) = cvar.wait_timeout(st, wait).unwrap_or_else(|e| e.into_inner());
                        st = guard;
                    }
                    seen = st.seq;
                    (st.has_profile, st.has_profile && !system_proxy_enabled())
                };
                let result = if has_profile && do_probe { Some(probe_internet()) } else { None };
                if !emit(result) {
                    break;
                }
            }
        });
        Self { shared }
    }

    pub fn update(&self, has_profile: bool, online: bool, wake: bool) {
        let (lock, cvar) = &*self.shared;
        let mut st = lock.lock().unwrap_or_else(|e| e.into_inner());
        st.has_profile = has_profile;
        st.online = online;
        if wake {
            st.seq = st.seq.wrapping_add(1);
            cvar.notify_one();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolve_online_handles_stale_ncsi_and_captive_portals() {
        // No active profile is always offline regardless of stale probe.
        assert!(!resolve_online(false, NcsiState::Internet, false, Some(true)));
        // Captive portal is always offline even if an IP answers.
        assert!(!resolve_online(true, NcsiState::Constrained, false, Some(true)));
        // Ethernet connected to router whose upstream ISP dropped while Windows NCSI still reports Internet.
        assert!(!resolve_online(true, NcsiState::Internet, false, Some(false)));
        // Upstream ISP recovered before Windows NCSI refreshed from LocalAccess.
        assert!(resolve_online(true, NcsiState::Local, false, Some(true)));
        // Before the first probe finishes, fall back to Windows NCSI.
        assert!(resolve_online(true, NcsiState::Internet, false, None));
        assert!(!resolve_online(true, NcsiState::Local, false, None));
        // Behind a configured corporate proxy, trust NCSI instead of direct TCP probes.
        assert!(resolve_online(true, NcsiState::Internet, true, Some(false)));
        assert!(!resolve_online(true, NcsiState::Local, true, Some(true)));
    }

    #[test]
    fn poll_interval_adapts_to_state_and_idle() {
        assert_eq!(poll_interval(true, true, 0), Duration::from_secs(10));
        assert_eq!(poll_interval(true, false, 0), Duration::from_secs(5));
        assert_eq!(poll_interval(false, false, 0), Duration::from_secs(15));
        assert_eq!(poll_interval(true, true, 300), Duration::from_secs(60));
        assert_eq!(poll_interval(true, false, 600), Duration::from_secs(60));
    }
}
