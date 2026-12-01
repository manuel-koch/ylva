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

//! Session identity of the conversation that issued a tool call, exposed to
//! `bash` tool children as `YLVA_SESSION_ID`.
//!
//! The ID travels with the tool's task instead of living in a process-wide
//! variable: the root conversation changes session on `/clear` and session
//! switches, and subagents run concurrently under their own session IDs.

use std::future::Future;

use uuid::Uuid;

/// Environment variable `bash` tool children receive.
pub(crate) const SESSION_ID_ENVIRONMENT_VARIABLE: &str = "YLVA_SESSION_ID";

tokio::task_local! {
    static TOOL_SESSION_ID: Uuid;
}

/// Run `future` with `session_id` as the calling conversation's session.
/// `None` runs it without a session.
pub(crate) async fn scope<F: Future>(session_id: Option<Uuid>, future: F) -> F::Output {
    match session_id {
        Some(session_id) => TOOL_SESSION_ID.scope(session_id, future).await,
        None => future.await,
    }
}

/// The session of the conversation whose tool call is running, if known.
pub(crate) fn get() -> Option<Uuid> {
    TOOL_SESSION_ID.try_with(|session_id| *session_id).ok()
}
