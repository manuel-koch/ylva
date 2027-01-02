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

//! What a tool call looks like to the grant evaluator.

use std::path::PathBuf;

use crate::sandbox::bash_command_extractor::{
    token_has_unquoted_brace_expansion, token_has_unquoted_glob, ArgvToken,
};

/// How the shell expands one argv token beyond its literal text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TokenExpansion {
    /// Literal text; quoting or escaping leaves no expansion.
    Literal,
    /// A leading unquoted `~`, which the shell expands to one path.
    Tilde,
    /// An unquoted glob (`*`, `?`, `[...]`) that may match several paths.
    Glob,
    /// An unquoted brace expansion (`{a,b}`) that may yield several words.
    Brace,
}

impl TokenExpansion {
    /// Whether a wildcard (`?` or a grant's trailing `*`) may match this
    /// token: literal text and a `~` expansion, which stays one argument.
    pub fn allows_wildcard(self) -> bool {
        matches!(self, TokenExpansion::Literal | TokenExpansion::Tilde)
    }

    /// Whether the expansion can change the number of arguments.
    pub fn may_change_argument_count(self) -> bool {
        !self.allows_wildcard()
    }
}

/// One argv token of a simple command.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandToken {
    /// The dequoted text.
    pub text: String,
    /// Whether the whole token was quoted in the source.
    pub quoted: bool,
    /// How the shell expands this token before the program sees it.
    pub expansion: TokenExpansion,
}

impl CommandToken {
    pub fn new(text: impl Into<String>, quoted: bool) -> Self {
        CommandToken {
            text: text.into(),
            quoted,
            expansion: TokenExpansion::Literal,
        }
    }

    /// The grant-layer token for one extracted argv token, keeping how the
    /// shell may expand it.
    pub(crate) fn from_argv(token: &ArgvToken) -> CommandToken {
        let expansion = if token_has_unquoted_glob(token) {
            TokenExpansion::Glob
        } else if token_has_unquoted_brace_expansion(token) {
            TokenExpansion::Brace
        } else if token.unquoted_text.starts_with('~') {
            TokenExpansion::Tilde
        } else {
            TokenExpansion::Literal
        };
        CommandToken {
            text: token.text.clone(),
            quoted: token.quoted,
            expansion,
        }
    }
}

/// An analysable simple command of a `bash` call.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandSubject {
    /// Program followed by its arguments.
    pub tokens: Vec<CommandToken>,
    /// Canonical directory from which the Bash tool starts.
    pub launch_directory: PathBuf,
    /// Whether this command is known to run from the launch directory.
    /// False after a command may have changed the shell's current directory.
    pub launch_directory_is_current: bool,
    /// The command starts with `NAME=value` assignments. No grant covers it.
    pub has_variable_assignment_prefix: bool,
}

impl CommandSubject {
    /// A token has an unquoted glob or brace expansion that can change the
    /// argument list. No grant covers such a command.
    pub fn has_unquoted_expansion(&self) -> bool {
        self.tokens
            .iter()
            .any(|token| token.expansion.may_change_argument_count())
    }
}

/// One top-level statement of a `bash` call.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CommandStatement {
    /// A simple command and whether the sandbox policy already approves it.
    Command {
        command: CommandSubject,
        policy_approved: bool,
    },
    /// A construct that can only be approved once (subshell, heredoc,
    /// substitution, control flow, non-harmless redirect).
    Unanalysable,
}

/// The single value a grant is matched against.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GrantSubject {
    /// Resolved (absolute, canonical as far as it exists) path.
    Path(PathBuf),
    /// A resolved path supplied with a leading home-directory shorthand.
    HomePath(PathBuf),
    Skill {
        name: String,
        source: PathBuf,
    },
    Command(CommandSubject),
    /// Canonical origin of the initial URL, omitting default ports.
    Origin(String),
    /// A tool whose grants carry no matcher.
    Unconditional,
}

/// How a tool call is offered to the grant evaluator.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GrantSubjects {
    /// The call cannot be covered by a grant.
    NotGrantable,
    /// One subject for the whole call.
    Single(GrantSubject),
    /// A `bash` call: each statement is judged separately.
    Commands(Vec<CommandStatement>),
}
