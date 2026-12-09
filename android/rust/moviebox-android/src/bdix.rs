//! BDIX provider reachability (CircleFTP, DhakaFlix).
//!
//! Both providers are HTTP services that only answer from Bangladeshi ISP networks peering
//! with BDIX — being on Wi-Fi, or in Bangladesh, does not imply access. The probe itself is
//! upstream's `providers::bdix::probe_reachability` (the same check the TUI runs at
//! startup); the app calls it at launch, when the active network changes, and from
//! Settings → Network, never on a timer.
use std::time::Duration;

use moviebox_tui::providers::ProviderKind;

use crate::core::{MovieBoxCore, unix_now};
use crate::error::CoreError;
use crate::runtime::run;

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct BdixStatus {
    pub circleftp_reachable: bool,
    pub dhakaflix_reachable: bool,
    /// Providers this probe switched on (they were reachable and disabled).
    pub newly_enabled: Vec<crate::types::ProviderId>,
    pub checked_at_secs: u64,
}

#[uniffi::export]
impl MovieBoxCore {
    /// Probes the BDIX providers. Reachable providers are enabled automatically, as the TUI
    /// does; unreachable ones are reported but their saved setting is left alone, so they
    /// come back by themselves on a BDIX network.
    pub async fn probe_bdix(&self, timeout_ms: u32) -> Result<BdixStatus, CoreError> {
        let timeout = Duration::from_millis(u64::from(timeout_ms.clamp(500, 10_000)));
        let reach =
            run(
                async move { Ok(moviebox_tui::providers::bdix::probe_reachability(timeout).await) },
            )
            .await?;

        let mut config = moviebox_tui::config::load();
        let mut newly_enabled = Vec::new();
        if reach.circleftp && !config.bdix_circleftp_enabled {
            config.bdix_circleftp_enabled = true;
            newly_enabled.push(crate::types::ProviderId::from_kind(
                ProviderKind::BdixCircleFtp,
            ));
        }
        if reach.dhakaflix && !config.bdix_dhakaflix_enabled {
            config.bdix_dhakaflix_enabled = true;
            newly_enabled.push(crate::types::ProviderId::from_kind(
                ProviderKind::BdixDhakaFlix,
            ));
        }
        config.bdix_probed = true;
        moviebox_tui::config::save(&config);
        log::info!(
            "bdix probe: circleftp={} dhakaflix={}",
            reach.circleftp,
            reach.dhakaflix
        );
        Ok(BdixStatus {
            circleftp_reachable: reach.circleftp,
            dhakaflix_reachable: reach.dhakaflix,
            newly_enabled,
            checked_at_secs: unix_now(),
        })
    }
}
