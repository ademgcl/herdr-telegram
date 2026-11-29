//! Workspace visibility for Telegram routes and asynchronous delivery.
use super::State;
use crate::{
    herdr::client::{list_agents, list_workspaces},
    types::{AgentRow, Res, WorkspaceInfo},
};

impl State {
    pub(crate) async fn pane_visible(&self, pane: &str) -> bool {
        self.cfg
            .skip_workspaces
            .allows_pane(&self.cfg.socket, pane)
            .await
    }

    pub(crate) async fn topic_visible(&self, chat: i64, thread: Option<i64>) -> bool {
        if self.cfg.forum == Some(chat)
            && let Some(pane) = thread.and_then(|thread| self.topics.pane_of_thread(thread))
        {
            return self.pane_visible(&pane).await;
        }
        true
    }

    pub(crate) async fn visible_workspaces(&self) -> Res<Vec<WorkspaceInfo>> {
        let spaces = list_workspaces(&self.cfg.socket).await?;
        let filter = &self.cfg.skip_workspaces;
        Ok(spaces
            .iter()
            .filter(|w| filter.allows_workspace(&spaces, &w.id))
            .cloned()
            .collect())
    }

    pub(crate) async fn workspace_visible(&self, id: &str) -> bool {
        let filter = &self.cfg.skip_workspaces;
        !filter.is_enabled()
            || self
                .visible_workspaces()
                .await
                .is_ok_and(|spaces| spaces.iter().any(|workspace| workspace.id == id))
    }

    pub(crate) async fn visible_agents(&self) -> Res<Vec<AgentRow>> {
        let mut rows = list_agents(&self.cfg.socket).await?;
        if let Some(panes) = self
            .cfg
            .skip_workspaces
            .visible_panes(&self.cfg.socket)
            .await
        {
            rows.retain(|row| panes.contains(&row.pane));
        }
        Ok(rows)
    }
}
