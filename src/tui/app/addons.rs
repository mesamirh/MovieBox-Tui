use super::App;
use crate::providers::addons::models::InstalledAddon;
use crate::tui::action::Action;
use crate::tui::overlay::NotificationKind;

impl App {
    fn spawn_manifest_sync(
        &self,
        manifest_url: String,
        force_refresh: bool,
        preserve_enabled: Option<bool>,
    ) {
        let client = self.service.addon_client.clone();
        let sender = self.action_sender.clone();
        let action_label = if force_refresh { "refresh" } else { "install" };

        tokio::spawn(async move {
            match client
                .fetch_manifest_with_options(&manifest_url, force_refresh)
                .await
            {
                Ok(manifest) => {
                    let mut installed = InstalledAddon::from_manifest(manifest_url, &manifest);
                    if let Some(enabled) = preserve_enabled {
                        installed.enabled = enabled;
                    }
                    let installed_for_save = installed.clone();
                    let _ = tokio::task::spawn_blocking(move || {
                        let mut addons = crate::config::load_addons();
                        if let Some(existing) = addons.iter_mut().find(|existing| {
                            existing.manifest_url == installed_for_save.manifest_url
                        }) {
                            *existing = installed_for_save;
                        } else {
                            addons.push(installed_for_save);
                        }
                        crate::config::save_addons(&addons);
                    })
                    .await;
                    sender
                        .send(Action::AddonManifestInstalled(Box::new(installed)))
                        .ok();
                }
                Err(err) => {
                    sender
                        .send(Action::SetStatus(format!(
                            "Error: Addon {action_label} failed: {err}"
                        )))
                        .ok();
                }
            }
        });
    }

    pub(super) async fn handle_addons(&mut self, action: Action) -> Option<()> {
        match action {
            Action::SwitchToStreamingMode => {
                self.reset_mode_state();
                self.state.set_mode(crate::tui::state::AppMode::Streaming);
                if self.state.active_provider == crate::providers::models::ProviderKind::Addons {
                    self.state.active_provider = crate::providers::models::ProviderKind::MovieBox;
                }
                self.announce_mode();
                self.persist_config();
            }

            Action::ShowAddonManager => {
                self.reset_transient_overlays();
                self.state.addon_manager_popup = true;
                self.state.input_mode = crate::tui::state::InputMode::Normal;
                self.load_installed_addons_from_config();
                self.state.addon_manager_selected =
                    usize::from(!self.state.installed_addons.is_empty());
                self.state.addon_input_active = false;
                self.state.addon_input_buffer.clear();
            }

            Action::AddonAddManifest(manifest_url) => {
                let url = manifest_url.trim().to_string();
                if url.is_empty() {
                    return None;
                }
                if !self.state.addons_enabled {
                    self.state.addons_enabled = true;
                    self.persist_config();
                }
                self.state.set_status_long("Verifying addon manifest...");
                self.spawn_manifest_sync(url, false, None);
            }

            Action::AddonManifestInstalled(installed) => {
                let installed = *installed;
                let version = installed.version.as_deref().unwrap_or("1.0.0").to_string();
                let name = installed.name.clone();
                let target_idx = if let Some(idx) = self
                    .state
                    .installed_addons
                    .iter()
                    .position(|existing| existing.manifest_url == installed.manifest_url)
                {
                    self.state.installed_addons[idx] = installed;
                    idx
                } else {
                    self.state.installed_addons.push(installed);
                    self.state.installed_addons.len() - 1
                };
                if self.state.addon_manager_popup {
                    self.state.addon_manager_selected = target_idx;
                    self.state.addon_input_active = false;
                    self.state.addon_input_buffer.clear();
                }
                let summary = format!("Installed {name} v{version}");
                self.state.set_status_default(summary.clone());
                self.state
                    .notify(NotificationKind::Info, "Addon Ready", summary);
            }

            Action::AddonRefresh(index) => {
                let addon = self.state.installed_addons.get(index).cloned()?;
                self.state
                    .set_status_long(format!("Refreshing {} manifest...", addon.name));
                self.spawn_manifest_sync(addon.manifest_url, true, Some(addon.enabled));
            }

            Action::AddonToggleEnabled(index) => {
                if index < self.state.installed_addons.len() {
                    if self.state.installed_addons[index].is_core() {
                        self.state.notify(
                            NotificationKind::Info,
                            "Core Provider",
                            "Cinemeta is the primary metadata provider and is locked enabled.",
                        );
                        return None;
                    }
                    self.state.installed_addons[index].enabled =
                        !self.state.installed_addons[index].enabled;
                    self.save_installed_addons();
                }
            }

            Action::AddonRemove(index) => {
                if index < self.state.installed_addons.len() {
                    if self.state.installed_addons[index].is_core() {
                        self.state.notify(
                            NotificationKind::Warning,
                            "Protected Addon",
                            "Cinemeta is the core metadata provider and cannot be uninstalled.",
                        );
                        return None;
                    }
                    let removed = self.state.installed_addons.remove(index);
                    self.save_installed_addons();
                    self.state.notify(
                        NotificationKind::Info,
                        "Addon Removed",
                        format!("Removed {}", removed.name),
                    );
                    if self.state.addon_manager_selected > self.state.installed_addons.len() {
                        self.state.addon_manager_selected = self.state.installed_addons.len();
                    }
                }
            }

            Action::AddonInputToggle(active) => {
                self.state.addon_input_active = active;
                self.state.addon_input_buffer.clear();
            }

            _ => return None,
        }
        None
    }
}
