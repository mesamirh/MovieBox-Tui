pub mod circleftp;
pub mod common;
pub mod dhakaflix;

/// Whether the BDIX providers answered. They are only reachable from Bangladeshi ISP
/// networks that peer with BDIX, so neither result says anything about general connectivity.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct BdixReachability {
    pub circleftp: bool,
    pub dhakaflix: bool,
}

/// Probes the CircleFTP API and the DhakaFlix mirrors (HEAD with a ranged-GET fallback, see
/// [`crate::net::probe_url`]). CircleFTP and DhakaFlix are checked concurrently; DhakaFlix
/// mirrors are tried in order until one answers. Shared by the TUI's startup check and by
/// embedding front ends.
pub async fn probe_reachability(timeout: std::time::Duration) -> BdixReachability {
    let (circleftp, dhakaflix) = tokio::join!(
        crate::net::probe_url(circleftp::client::POSTS_URL, timeout),
        async {
            for (server, _) in dhakaflix::client::SERVERS {
                if crate::net::probe_url(server, timeout).await {
                    return true;
                }
            }
            false
        }
    );
    BdixReachability {
        circleftp,
        dhakaflix,
    }
}
