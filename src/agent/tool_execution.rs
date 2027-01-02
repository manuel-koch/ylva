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

use super::*;

/// Short upper bound for a cooperative tool to drain partial output after
/// cancellation. Non-cooperative tools still use the drop fallback.
const CANCELLATION_DRAIN_TIMEOUT: Duration = Duration::from_millis(100);

/// A queued tool call awaiting approval, with its tool-defined timeout.
///
/// Once approved, [`PendingTool::execute`] runs the tool in its own task and
/// reports completion through `agent_tx` so the loop never blocks on a tool.
pub struct PendingTool {
    pub call: Box<dyn ToolCall>,
    pub(super) original_arguments: Option<serde_json::Value>,
    pub(super) published_approval: Option<approval_trail::PublishedApproval>,
}
impl PendingTool {
    /// Queue a call that has not yet been presented for approval.
    pub fn new(call: Box<dyn ToolCall>) -> Self {
        Self {
            call,
            original_arguments: None,
            published_approval: None,
        }
    }

    pub(super) fn approval_parent(&self) -> Option<approval_trail::RecordId> {
        let published = self.published_approval.as_ref()?;
        published.record_id.or_else(|| {
            approval_trail::check(
                self.call.name(),
                self.call.id(),
                &published.check,
                approval_trail::Phase::Admission,
                None,
            )
        })
    }

    /// Spawn the tool in its own task, bounded by `timeout_secs` (or the
    /// default) and a per-tool `CancellationToken`. Completion is reported via
    /// `agent_tx` (`ToolDone`/`ToolError`/`ToolKilled`); returns the token the
    /// outer loop stores as the running tool's cancel. `session_id` is the
    /// session of the calling conversation (a subagent's own run id), exposed
    /// to `bash` children as `YLVA_SESSION_ID`.
    pub fn execute(
        self,
        agent_tx: mpsc::Sender<(u64, AgentEvent)>,
        generation: u64,
        _max_output_tokens: Option<usize>,
        session_id: Option<Uuid>,
    ) -> CancellationToken {
        let cancel = CancellationToken::new();
        let run_cancel = cancel.clone();
        let id = self.call.id();
        let name = self.call.name().to_string();
        let timeout_secs = self.call.timeout_secs();
        // Captured before `run()` consumes the call so failure events can
        // lead with the same body sections the pending/running bubble showed
        // (e.g. bash's `Label`/`Command`), keeping replay identical to live.
        let pending_content_sections = self.call.pending_content_sections();
        let span = tracing::info_span!("tool_execute", tool = %name, tool_call_id = %id);
        tokio::spawn(crate::active_session::scope(
            session_id,
            async move {
                let started_at = std::time::Instant::now();
                let mut tool_future = Box::pin(async {
                    let result = self.call.run(run_cancel.clone()).await;
                    let elapsed = started_at.elapsed();
                    (result, elapsed)
                });
                let outcome = tokio::select! {
                    biased;
                    result = tokio::time::timeout(Duration::from_secs(timeout_secs), &mut tool_future) => result,
                    _ = run_cancel.cancelled() => {
                        // Cancellation is cooperative: give the tool one short
                        // chance to drain and return partial output before the
                        // drop fallback discards it.
                        match tokio::time::timeout(CANCELLATION_DRAIN_TIMEOUT, &mut tool_future).await {
                            Ok(result) => Ok(result),
                            Err(_) => {
                                let _ = agent_tx
                                    .send((
                                        generation,
                                        AgentEvent::ToolKilled {
                                            id,
                                            name: name.clone(),
                                        },
                                    ))
                                    .await;
                                return;
                            }
                        }
                    }
                };
                match outcome {
                    Ok((Ok(tool_output), duration)) => {
                        let result_metadata = tool_output
                            .metadata()
                            .filter(|m| !m.as_object().map(|o| o.is_empty()).unwrap_or(true));
                        let result_metadata_schema = result_metadata.as_ref().and_then(|_| {
                            tool_output
                                .metadata_schema()
                                .and_then(|schema| serde_json::to_value(schema).ok())
                        });
                        let result = tool_output.text();
                        let display_result = tool_output.display_text();
                        let summary = tool_output.display_summary();
                        let content_sections = tool_output.content_sections();
                        let attachments = tool_output.attachments();
                        let _ = agent_tx
                            .send((
                                generation,
                                AgentEvent::ToolDone {
                                    id,
                                    name,
                                    result,
                                    requires_complete_delivery: tool_output
                                        .requires_complete_delivery(),
                                    display_result,
                                    result_metadata,
                                    result_metadata_schema,
                                    summary,
                                    duration,
                                    duration_measured: true,
                                    content_sections,
                                    attachments,
                                },
                            ))
                            .await;
                    }
                    Ok((Err(error), duration)) => {
                        let output = error.output().filter(|s| !s.is_empty()).map(str::to_string);
                        let is_output_truncated = error.is_output_truncated();
                        let mut content_sections = pending_content_sections;
                        if let Some(output) = &output {
                            let label = if is_output_truncated {
                                "Partial output"
                            } else {
                                "Output"
                            };
                            content_sections.push(crate::agent::tools::Section::Content(
                                crate::agent::tools::ContentSection {
                                    label: Some(label.to_string()),
                                    content: output.clone(),
                                    file_extension: None,
                                    line_number_offset: None,
                                },
                            ));
                        }
                        let _ = agent_tx
                            .send((
                                generation,
                                AgentEvent::ToolError {
                                    id,
                                    name,
                                    error: error.to_string(),
                                    output,
                                    is_output_truncated,
                                    duration,
                                    duration_measured: true,
                                    content_sections,
                                },
                            ))
                            .await;
                    }
                    Err(_elapsed) => {
                        let message = format!("Tool '{name}' timed out after {timeout_secs}s");
                        let _ = agent_tx
                            .send((
                                generation,
                                AgentEvent::ToolError {
                                    id,
                                    name,
                                    error: message,
                                    output: None,
                                    is_output_truncated: false,
                                    duration: started_at.elapsed(),
                                    duration_measured: true,
                                    content_sections: pending_content_sections,
                                },
                            ))
                            .await;
                    }
                }
            }
            .instrument(span),
        ));
        cancel
    }
}
impl std::fmt::Debug for PendingTool {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("PendingTool")
            .field("name", &self.call.name())
            .field("id", &self.call.id())
            .finish()
    }
}
