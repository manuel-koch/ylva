// Copyright © 2026 Manuel Koch
//
// Licensed under the Apache License, Version 2.0 (the "License");
// you may not use this file except in compliance with the License.
// You may obtain a copy of the License at
//
//     http://www.apache.org/licenses/LICENSE-2.0
//
// Unless required by applicable law or agreed to in writing, software
// distributed under the License is distributed on an "AS IS" BASIS,
// WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
// See the License for the specific language governing permissions and
// limitations under the License.

//! Subagent lifecycle records and transcript persistence.

use uuid::Uuid;

use super::title::subagent_title_outcome;
use super::{
    now_timestamp, CompactionRecord, ModelParameters, Store, StoreError, StoreEvent, EVENT_VERSION,
};
use crate::agent::Message;
use crate::subagent_manager::FinishResultOrigin;

/// What a finished subagent's session file records about the run besides its
/// messages and compactions.
#[derive(Debug, Clone, Default)]
pub struct SubagentSessionHeader {
    /// The subagent's own resolved provider-connection/model. `None` (the
    /// engine configuration could not be resolved) leaves the header's pair
    /// empty and skips the initial [`StoreEvent::ModelChanged`] record rather
    /// than persisting a misleading empty one.
    pub provider_connection_and_model: Option<(String, String)>,
    /// The subagent's type, stamped into its header.
    pub agent_type: Option<String>,
    /// The engine's effective parameters, recorded with the initial
    /// `ModelChanged` event.
    pub parameters: ModelParameters,
    /// Names of the tools the subagent was registered with, stamped into its
    /// header so `/status` of the finished run can list them.
    pub allowed_tools: Vec<String>,
}

impl Store {
    /// Enqueue the `subagent_start` record written to the **parent** session
    /// before a subagent run begins.
    pub fn record_subagent_start(
        &self,
        run_id: Uuid,
        call_id: Uuid,
        agent_type: &str,
        task: &str,
        label: &str,
    ) {
        self.record_event(StoreEvent::SubagentStart {
            version: EVENT_VERSION,
            created_at: now_timestamp(),
            id: run_id,
            parent_session: self.inner.session_id,
            call_id,
            agent_type: agent_type.to_string(),
            task: task.to_string(),
            label: label.to_string(),
        });
    }

    /// Enqueue the `subagent_result` record written to the **parent** session
    /// when a subagent run completes.
    pub fn record_subagent_result(
        &self,
        run_id: Uuid,
        call_id: Uuid,
        status: &str,
        result: Option<String>,
        sources: Vec<String>,
        origin: FinishResultOrigin,
    ) {
        self.record_subagent_finish(&crate::subagent_manager::FinishResult {
            run_id,
            call_id,
            status: status.to_string(),
            result,
            error: None,
            sources,
            origin,
            run_duration: None,
        });
    }

    /// Enqueue a canonical outcome, retaining measured-duration availability.
    pub(crate) fn record_subagent_finish(&self, finish: &crate::subagent_manager::FinishResult) {
        self.record_event(StoreEvent::SubagentResult {
            run_duration: Some(finish.run_duration),
            version: EVENT_VERSION,
            completed_at: now_timestamp(),
            id: finish.run_id,
            parent_session: self.inner.session_id,
            call_id: finish.call_id,
            status: finish.status.clone(),
            result: finish.result.clone().or_else(|| finish.error.clone()),
            sources: finish.sources.clone(),
            origin: finish.origin,
        });
    }

    /// Write a completed subagent transcript **once**, into its own
    /// sub-session file under the same `project_key`, with its own `meta`
    /// header titled asynchronously from the first explicit user message and
    /// structured `agent_finish` outcome, or a complete assistant reply. Subagent
    /// transcripts are never streamed live.
    ///
    /// `provider_connection_and_model` is the subagent's own resolved engine —
    /// which can differ from the parent's. `None` (the subagent's engine
    /// configuration could not be resolved) falls back to an empty
    /// `meta.provider_connection`/`model`
    /// pair and skips the initial [`StoreEvent::ModelChanged`] record rather
    /// than persisting a misleading empty one. The supplied messages retain
    /// their order and are persisted as given.
    pub async fn write_subagent_transcript(
        &self,
        provider_connection_and_model: Option<(&str, &str)>,
        messages: &[Message],
    ) -> Result<Uuid, StoreError> {
        Ok(self
            .write_subagent_transcript_store(provider_connection_and_model, messages)
            .await?
            .session_id())
    }

    /// Write a subagent transcript and retain its store handle for follow-up
    /// metadata operations such as utility-engine title generation.
    pub async fn write_subagent_transcript_store(
        &self,
        provider_connection_and_model: Option<(&str, &str)>,
        messages: &[Message],
    ) -> Result<Store, StoreError> {
        let (provider_connection, model) = provider_connection_and_model.unwrap_or(("", ""));
        let subagent_store = self.start_new_session(
            provider_connection,
            model,
            Some(self.inner.session_id),
            None,
        )?;
        if provider_connection_and_model.is_some() {
            subagent_store.record_model_changed(
                provider_connection,
                model,
                &ModelParameters::default(),
            );
        }
        subagent_store.record_subagent_transcript_messages(messages);
        subagent_store.flush().await;
        Ok(subagent_store)
    }

    /// Write a subagent transcript using the subagent run id as its session id.
    /// Parent `subagent_start` records already persist that run id, so this stable
    /// path lets replay locate the transcript without adding another
    /// cross-file identifier to the parent event schema.
    pub async fn write_subagent_transcript_for_run(
        &self,
        run_id: Uuid,
        header: &SubagentSessionHeader,
        messages: &[Message],
        compactions: &[CompactionRecord],
    ) -> Result<Uuid, StoreError> {
        Ok(self
            .write_subagent_transcript_for_run_store(run_id, header, messages, compactions)
            .await?
            .session_id())
    }

    /// Write a subagent transcript using the run id and retain its store handle
    /// for follow-up metadata operations. `header` is stamped into the
    /// subagent's session file and `compactions` are every compaction the run
    /// applied (a subagent has no live store, so they are persisted here),
    /// which together let `/status` be derived for the finished run.
    pub async fn write_subagent_transcript_for_run_store(
        &self,
        run_id: Uuid,
        header: &SubagentSessionHeader,
        messages: &[Message],
        compactions: &[CompactionRecord],
    ) -> Result<Store, StoreError> {
        let (provider_connection, model) = header
            .provider_connection_and_model
            .as_ref()
            .map_or(("", ""), |(connection, model)| {
                (connection.as_str(), model.as_str())
            });
        let subagent_store = self.start_new_session_with_id(
            run_id,
            provider_connection,
            model,
            Some(self.inner.session_id),
            header.agent_type.as_deref(),
            (!header.allowed_tools.is_empty()).then(|| header.allowed_tools.clone()),
        )?;
        if header.provider_connection_and_model.is_some() {
            subagent_store.record_model_changed(provider_connection, model, &header.parameters);
        }
        subagent_store.record_subagent_transcript_messages(messages);
        for record in compactions {
            subagent_store.record_compaction(record);
        }
        subagent_store.flush().await;
        Ok(subagent_store)
    }

    fn record_subagent_transcript_messages(&self, messages: &[Message]) {
        for message in messages {
            self.record_message(message);
        }
        self.lock_title_snapshot().completed_subagent_outcome = subagent_title_outcome(messages);
    }
}
