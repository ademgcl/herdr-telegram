//! Telegram visibility based on live Herdr workspace labels.
use crate::{
    herdr::{labels::pane_facts, workspaces::list_workspaces},
    types::WorkspaceInfo,
};
use std::collections::HashSet;

#[derive(Clone, Default)]
pub(crate) struct WorkspaceFilter(HashSet<String>);

impl WorkspaceFilter {
    pub(crate) fn parse(value: &str) -> Self {
        Self(
            value
                .split(',')
                .map(str::trim)
                .filter(|label| !label.is_empty())
                .map(str::to_owned)
                .collect(),
        )
    }

    pub(crate) fn allows_label(&self, label: &str) -> bool {
        !self.0.contains(label)
    }

    pub(crate) fn is_enabled(&self) -> bool {
        !self.0.is_empty()
    }

    pub(crate) fn allows_workspace(&self, spaces: &[WorkspaceInfo], id: &str) -> bool {
        if !self.is_enabled() {
            return true;
        }
        let mut matches = spaces.iter().filter(|w| w.id == id);
        matches.next().is_some_and(|w| {
            !matches!(w.id.as_str(), "" | "?")
                && !matches!(w.label.as_str(), "" | "?")
                && self.allows_label(&w.label)
                && matches.next().is_none()
        })
    }

    /// None means the filter is disabled. Failed or partial reads allow
    /// only panes whose workspace can be identified unambiguously.
    pub(crate) async fn visible_panes(&self, socket: &str) -> Option<HashSet<String>> {
        if !self.is_enabled() {
            return None;
        }
        let (facts, spaces) = tokio::join!(pane_facts(socket), list_workspaces(socket));
        let (Ok(facts), Ok(spaces)) = (facts, spaces) else {
            return Some(HashSet::new());
        };
        Some(
            facts
                .into_iter()
                .filter(|(_, facts)| self.allows_workspace(&spaces, &facts.ws))
                .map(|(pane, _)| pane)
                .collect(),
        )
    }

    pub(crate) async fn allows_pane(&self, socket: &str, pane: &str) -> bool {
        self.visible_panes(socket)
            .await
            .is_none_or(|panes| panes.contains(pane))
    }
}
