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

//! Matchers for `bash` grants: one simple command, literal program and
//! arguments, with a standalone `?` placeholder per argument position and an
//! optional trailing `*`.
//!
//! Each `?` matches exactly one argument, so a variable argument in the
//! middle of a command is expressible (`bd update ? --claim`). The trailing
//! `*` means "one or more further arguments" — deliberately different from
//! configured `[tools.bash]` rules, where a trailing `*` stands for exactly
//! one argument and `**` for one or more. `?` and `*` share the same
//! expansion policy: literal arguments and a leading `~` may be matched,
//! while unquoted glob (`*`, `?`, `[...]`) and brace expansion can change
//! the argument list and stay uncovered (`git log *` does not approve
//! `git log *.md`). Quoting is preserved: a quoted `*` or `?` is a literal
//! argument, not a wildcard. `**` and an unquoted `?` in program position
//! are invalid.

use super::subject::{CommandSubject, CommandToken, TokenExpansion};
use super::GrantError;
use crate::sandbox::bash_command_extractor::{
    extract, token_has_unquoted_brace_expansion, token_has_unquoted_glob, ExtractedStatement,
    ExtractionResult,
};
use std::path::{Path, PathBuf};

/// Longest leading token run [`propose_command_rule`] copies verbatim.
pub const MAXIMUM_PROPOSED_TOKENS: usize = 4;

/// One token of a rule: a literal argument or a single-argument placeholder.
#[derive(Debug, Clone, PartialEq, Eq)]
enum RuleToken {
    Literal(CommandToken),
    /// A standalone unquoted `?`: exactly one argument in this position.
    Placeholder,
}

impl RuleToken {
    /// The token's text; `?` for a placeholder.
    fn text(&self) -> &str {
        match self {
            RuleToken::Literal(token) => token.text.as_str(),
            RuleToken::Placeholder => "?",
        }
    }

    fn is_placeholder(&self) -> bool {
        matches!(self, RuleToken::Placeholder)
    }

    /// Whether this rule position covers one actual argument. A literal
    /// argument is compared by text and must not be an expanded token, so
    /// `'~/x'` never stands in for the plain `~/x` (or the reverse). A
    /// placeholder covers any token a wildcard may match.
    fn matches(&self, actual: &CommandToken) -> bool {
        match self {
            RuleToken::Literal(expected) => {
                actual.expansion == TokenExpansion::Literal && expected.text == actual.text
            }
            RuleToken::Placeholder => actual.expansion.allows_wildcard(),
        }
    }
}

/// The rule's tokens as plain [`CommandToken`]s for
/// [`non_grantable_reason`], which judges program, arguments and flags.
fn rule_command_tokens(tokens: &[RuleToken]) -> Vec<CommandToken> {
    tokens
        .iter()
        .map(|token| match token {
            RuleToken::Literal(token) => token.clone(),
            RuleToken::Placeholder => CommandToken::new("?", false),
        })
        .collect()
}

/// A validated `bash` grant matcher.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandRule {
    text: String,
    tokens: Vec<RuleToken>,
    trailing_wildcard: bool,
}

/// How widely a command rule matches.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CommandRuleScope {
    /// Matches exactly the listed program and arguments.
    Exact,
    /// Matches the listed tokens plus one or more further arguments.
    Prefix,
}

impl CommandRule {
    /// Validate a stored or user-edited rule.
    pub fn parse(text: &str) -> Result<CommandRule, GrantError> {
        let text = text.trim();
        if text.is_empty() {
            return Err(GrantError::new("the command rule must not be empty"));
        }
        if text.contains(['\n', '\r']) {
            return Err(GrantError::new("the command rule must be a single line"));
        }
        let command = match extract(text) {
            ExtractionResult::ParseFailed => {
                return Err(GrantError::new(
                    "the command rule is not valid shell syntax",
                ))
            }
            ExtractionResult::Statements(statements) => match statements.as_slice() {
                [ExtractedStatement::Command(command)] => command.clone(),
                _ => {
                    return Err(GrantError::new(
                        "the command rule must be a single simple command (no pipes, lists, \
                         redirects or substitutions)",
                    ))
                }
            },
        };
        if command.has_variable_assignment_prefix {
            return Err(GrantError::new(
                "the command rule must not start with a variable assignment",
            ));
        }
        if command.backgrounded {
            return Err(GrantError::new("the command rule must not be backgrounded"));
        }
        if command.argv.first().is_some_and(|program| {
            relative_program_path(&program.text).is_some()
                && (token_has_unquoted_glob(program)
                    || token_has_unquoted_brace_expansion(program)
                    || program.unquoted_text.starts_with('~'))
        }) {
            return Err(GrantError::new(
                "the executable path in a `./` rule must be literal",
            ));
        }
        let mut tokens = Vec::new();
        let mut trailing_wildcard = false;
        let last_index = command.argv.len().saturating_sub(1);
        for (index, token) in command.argv.iter().enumerate() {
            if token_has_unquoted_glob(token) {
                if index == last_index && index >= 1 && !token.quoted && token.text == "*" {
                    trailing_wildcard = true;
                    continue;
                }
                if !token.quoted && token.text == "?" && token.unquoted_text == "?" {
                    if index == 0 {
                        return Err(GrantError::new(
                            "a `?` placeholder cannot be the program of a rule",
                        ));
                    }
                    tokens.push(RuleToken::Placeholder);
                    continue;
                }
                return Err(GrantError::new(
                    "only a standalone `?` placeholder and a single trailing `*` are wildcards; \
                     quote any other `*`, `?` or `[` to match it literally (`**` is not allowed)",
                ));
            }
            if token_has_unquoted_brace_expansion(token) {
                return Err(GrantError::new(
                    "the command rule must not contain an unquoted brace expansion",
                ));
            }
            if token.unquoted_text.starts_with('~') {
                return Err(GrantError::new("the command rule must not contain `~`"));
            }
            tokens.push(RuleToken::Literal(CommandToken {
                text: token.text.clone(),
                quoted: token.quoted,
                expansion: TokenExpansion::Literal,
            }));
        }
        if tokens.is_empty() {
            return Err(GrantError::new("the command rule needs a program"));
        }
        let wildcard = trailing_wildcard || tokens.iter().any(RuleToken::is_placeholder);
        if let Some(reason) = non_grantable_reason(&rule_command_tokens(&tokens), wildcard) {
            return Err(GrantError::new(reason));
        }
        Ok(CommandRule {
            text: text.to_string(),
            tokens,
            trailing_wildcard,
        })
    }

    /// Validate an edited rule for a dialog row: it must keep the row's
    /// program and match the row's actual command.
    pub fn parse_for_command(
        text: &str,
        command: &CommandSubject,
    ) -> Result<CommandRule, GrantError> {
        let rule = CommandRule::parse(text)?;
        if !rule.program_matches(command) {
            return Err(GrantError::new(
                "the program of the rule must stay the program of the command",
            ));
        }
        if !rule.matches(command) {
            return Err(GrantError::new(rule.describe_mismatch(command)));
        }
        Ok(rule)
    }

    /// Why a rule with the right program does not cover `command`: a specific
    /// reason for an arity mismatch, the generic one otherwise.
    fn describe_mismatch(&self, command: &CommandSubject) -> String {
        let command_arguments = command.tokens.len().saturating_sub(1);
        if self.trailing_wildcard && command.tokens.len() <= self.tokens.len() {
            return "a trailing `*` needs at least one further argument; widen the rule by \
                    dropping tokens before the `*`"
                .to_string();
        }
        if self.has_placeholder() && command.tokens.len() != self.tokens.len() {
            return format!(
                "each `?` placeholder matches exactly one argument: the rule needs {} \
                 argument(s) but the command has {command_arguments}",
                self.tokens.len().saturating_sub(1)
            );
        }
        "the rule does not match the command being approved".to_string()
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    /// The literal program token.
    pub fn program(&self) -> Option<&str> {
        self.tokens.first().map(RuleToken::text)
    }

    /// Whether this rule's executable selector covers `command`'s program.
    pub(crate) fn program_matches(&self, command: &CommandSubject) -> bool {
        let (Some(RuleToken::Literal(expected)), Some(actual)) =
            (self.tokens.first(), command.tokens.first())
        else {
            return false;
        };
        if actual.expansion != TokenExpansion::Literal {
            return false;
        }
        match relative_program_path(&expected.text) {
            Some(relative) => program_paths_match(
                relative,
                &actual.text,
                &command.launch_directory,
                command.launch_directory_is_current,
            ),
            None => expected.text == actual.text,
        }
    }

    pub fn scope(&self) -> CommandRuleScope {
        if self.trailing_wildcard {
            CommandRuleScope::Prefix
        } else {
            CommandRuleScope::Exact
        }
    }

    /// Whether any argument position is a `?` placeholder.
    pub fn has_placeholder(&self) -> bool {
        self.tokens.iter().any(RuleToken::is_placeholder)
    }

    /// Whether the rule covers more than the one command it was written for
    /// (wildcard, placeholder, or an interpreter that runs whatever file it is
    /// given).
    pub fn is_wider(&self) -> bool {
        self.trailing_wildcard
            || self.has_placeholder()
            || is_interpreter(self.program().unwrap_or_default())
    }

    /// Whether the rule covers `command`.
    pub fn matches(&self, command: &CommandSubject) -> bool {
        if command.has_unquoted_expansion()
            || command.has_variable_assignment_prefix
            || non_grantable_reason(&command.tokens, false).is_some()
        {
            return false;
        }
        let argv = &command.tokens;
        let length_matches = if self.trailing_wildcard {
            argv.len() > self.tokens.len()
        } else {
            argv.len() == self.tokens.len()
        };
        if !length_matches || !self.program_matches(command) {
            return false;
        }
        let arguments_match = self
            .tokens
            .iter()
            .skip(1)
            .zip(argv.iter().skip(1))
            .all(|(expected, actual)| expected.matches(actual));
        if !arguments_match {
            return false;
        }
        !self.trailing_wildcard
            || argv
                .iter()
                .skip(self.tokens.len())
                .all(|token| token.expansion.allows_wildcard())
    }
}

fn relative_program_path(program: &str) -> Option<&Path> {
    let relative = program.strip_prefix("./")?;
    (!relative.is_empty()).then(|| Path::new(program))
}

fn resolve_program_path(path: &Path, current_directory: Option<&Path>) -> Option<PathBuf> {
    if !path.is_absolute() && !path.to_string_lossy().contains('/') {
        return None;
    }
    let requested = if path.is_absolute() {
        path.to_path_buf()
    } else {
        current_directory?.join(path)
    };
    let absolute = std::path::absolute(&requested).unwrap_or(requested);
    Some(crate::sandbox::SandboxContext::canonicalize_best_effort(
        &absolute,
    ))
}

fn program_paths_match(
    relative_program: &Path,
    actual_program: &str,
    launch_directory: &Path,
    launch_directory_is_current: bool,
) -> bool {
    let Some(expected) = resolve_program_path(&launch_directory.join(relative_program), None)
    else {
        return false;
    };
    let actual_path = Path::new(actual_program);
    let actual_directory = if actual_path.is_absolute() {
        if !launch_directory_is_current && !expected.starts_with(launch_directory) {
            return false;
        }
        None
    } else if launch_directory_is_current {
        Some(launch_directory)
    } else {
        return false;
    };
    let Some(actual) = resolve_program_path(actual_path, actual_directory) else {
        return false;
    };
    expected == actual
}

/// Programs that run whatever file they are given.
const INTERPRETERS: &[&str] = &["python", "node", "perl", "ruby", "php", "sh", "bash", "zsh"];

fn program_name(program: &str) -> &str {
    program.rsplit('/').next().unwrap_or(program)
}

fn is_interpreter(program: &str) -> bool {
    let name = program_name(program);
    INTERPRETERS.iter().any(|interpreter| {
        name.strip_prefix(interpreter).is_some_and(|rest| {
            rest.chars()
                .all(|character| character.is_ascii_digit() || character == '.')
        })
    })
}

/// Inline-code flags: single-letter flags (also inside clusters such as
/// `-lc`) and long flags of an interpreter.
fn inline_code_flags(name: &str) -> (&'static [char], &'static [&'static str]) {
    let base = INTERPRETERS
        .iter()
        .find(|interpreter| {
            name.strip_prefix(**interpreter).is_some_and(|rest| {
                rest.chars()
                    .all(|character| character.is_ascii_digit() || character == '.')
            })
        })
        .copied()
        .unwrap_or("");
    match base {
        "python" => (&['c'], &[]),
        "node" => (&['e', 'p'], &["--eval", "--print"]),
        "perl" | "ruby" => (&['e', 'E'], &[]),
        "php" => (&['r'], &[]),
        "sh" | "bash" | "zsh" => (&['c'], &[]),
        _ => (&[], &[]),
    }
}

fn has_inline_code_flag(name: &str, arguments: &[CommandToken]) -> bool {
    let (short_flags, long_flags) = inline_code_flags(name);
    arguments.iter().any(|argument| {
        let text = argument.text.as_str();
        if let Some(long) = text.strip_prefix("--") {
            long_flags.iter().any(|flag| {
                let flag = &flag[2..];
                long == flag || long.starts_with(&format!("{flag}="))
            })
        } else if let Some(cluster) = text.strip_prefix('-') {
            cluster
                .chars()
                .any(|character| short_flags.contains(&character))
        } else {
            false
        }
    })
}

/// Why no grant may cover a command with these `tokens` (`wildcard`: with a
/// trailing `*`), or `None` when it is grantable. Static table: shell-state
/// builtins, wrappers (never unwrapped), interpreters with inline code,
/// destructive programs with a wildcard, `$`/`~` in matched tokens.
pub fn non_grantable_reason(tokens: &[CommandToken], wildcard: bool) -> Option<&'static str> {
    let program = tokens.first()?.text.as_str();
    let name = program_name(program);
    let arguments = &tokens[1..];
    if matches!(
        name,
        "cd" | "pushd" | "popd" | "export" | "source" | "." | "unset" | "alias" | "eval" | "exec"
    ) {
        return Some("shell-state commands and code evaluation cannot be granted");
    }
    if matches!(
        name,
        "env" | "xargs" | "sudo" | "doas" | "nohup" | "time" | "timeout" | "watch"
    ) {
        return Some("wrapper commands run other programs and cannot be granted");
    }
    if name == "find"
        && (wildcard
            || arguments.iter().any(|argument| {
                matches!(
                    argument.text.as_str(),
                    "-exec" | "-execdir" | "-ok" | "-okdir" | "-delete"
                )
            }))
    {
        return Some("`find` with `-exec`/`-delete` (or a wildcard) cannot be granted");
    }
    if is_interpreter(program) && (wildcard || has_inline_code_flag(name, arguments)) {
        return Some("interpreters with inline code (or a wildcard) cannot be granted");
    }
    if wildcard
        && (matches!(name, "rm" | "dd" | "chmod" | "chown" | "mv") || name.starts_with("mkfs"))
    {
        return Some(
            "destructive programs cannot be granted with a wildcard; grant exact arguments",
        );
    }
    if tokens
        .iter()
        .any(|token| token.text.contains('$') && !token.quoted)
    {
        return Some("arguments with an unquoted `$` cannot be granted");
    }
    None
}

fn quote_token(token: &CommandToken, is_program: bool) -> String {
    let safe = !token.text.is_empty()
        && !(is_program && token.text.contains('='))
        && token
            .text
            .chars()
            .all(|character| character.is_ascii_alphanumeric() || "_@%+=:,./-".contains(character));
    if safe {
        token.text.clone()
    } else {
        format!("'{}'", token.text.replace('\'', "'\\''"))
    }
}

fn is_path_like(text: &str) -> bool {
    text.contains('/') || text.starts_with('.') || text.starts_with('~')
}

fn proposed_relative_program(command: &CommandSubject, program: &str) -> Option<String> {
    if !Path::new(program).is_absolute() {
        return None;
    }
    let absolute_program = resolve_program_path(Path::new(program), None)?;
    let relative_program = absolute_program
        .strip_prefix(&command.launch_directory)
        .ok()?;
    if relative_program.as_os_str().is_empty() {
        return None;
    }
    let relative_program = relative_program.to_string_lossy().replace('\\', "/");
    let rule_program = format!("./{relative_program}");
    let relative = relative_program_path(&rule_program)?;
    program_paths_match(
        relative,
        program,
        &command.launch_directory,
        command.launch_directory_is_current,
    )
    .then_some(rule_program)
}

/// Propose the default matcher for a dialog row: leading tokens verbatim
/// (flags included), capped at [`MAXIMUM_PROPOSED_TOKENS`]; stops at the
/// first path-like, quoted or glob/expansion argument; a trailing `*` only
/// when tokens were dropped, so a short all-literal command proposes an exact
/// matcher. An absolute executable below the launch directory is proposed as
/// `./<relative-path>`. `None` when the proposal is not grantable.
pub fn propose_command_rule(command: &CommandSubject) -> Option<CommandRule> {
    let mut kept = Vec::new();
    for (index, token) in command.tokens.iter().enumerate() {
        if index >= MAXIMUM_PROPOSED_TOKENS {
            break;
        }
        if index == 0 {
            if let Some(relative_program) = proposed_relative_program(command, &token.text) {
                kept.push(quote_token(
                    &CommandToken::new(relative_program, false),
                    true,
                ));
                continue;
            }
        }
        let stops = index > 0
            && (token.quoted
                || is_path_like(&token.text)
                || token.text.contains(['*', '?', '[', '{', '$', '\\', '`']));
        if stops {
            break;
        }
        kept.push(quote_token(token, index == 0));
    }
    let dropped = kept.len() < command.tokens.len();
    let mut text = kept.join(" ");
    if dropped {
        text.push_str(" *");
    }
    let rule = CommandRule::parse(&text).ok()?;
    rule.matches(command).then_some(rule)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn command(source: &str) -> CommandSubject {
        command_at(source, Path::new("/work"), true)
    }

    fn command_at(
        source: &str,
        launch_directory: &Path,
        launch_directory_is_current: bool,
    ) -> CommandSubject {
        subject_at(source, launch_directory, launch_directory_is_current)
            .unwrap_or_else(|| panic!("not a single command: {source:?}"))
    }

    fn subject_at(
        source: &str,
        launch_directory: &Path,
        launch_directory_is_current: bool,
    ) -> Option<CommandSubject> {
        let launch_directory =
            crate::sandbox::SandboxContext::canonicalize_best_effort(launch_directory);
        let statements = match extract(source) {
            ExtractionResult::Statements(statements) => statements,
            ExtractionResult::ParseFailed => return None,
        };
        let ExtractedStatement::Command(extracted) = statements.first()? else {
            return None;
        };
        Some(CommandSubject {
            tokens: extracted.argv.iter().map(CommandToken::from_argv).collect(),
            launch_directory,
            launch_directory_is_current,
            has_variable_assignment_prefix: extracted.has_variable_assignment_prefix,
        })
    }

    fn covers(rule: &str, source: &str) -> bool {
        CommandRule::parse(rule).unwrap().matches(&command(source))
    }

    /// Whether `rule` covers `source`, which may be an unanalysable script: no
    /// grant ever covers those.
    fn covers_script(rule: &str, source: &str) -> bool {
        let rule = CommandRule::parse(rule).unwrap();
        subject_at(source, Path::new("/work"), true).is_some_and(|subject| rule.matches(&subject))
    }

    #[test]
    fn exact_rules_match_only_the_same_program_and_arguments() {
        assert!(covers("foo", "foo"));
        assert!(!covers("foo", "foo bar"));
        assert!(covers("foo bar", "foo bar"));
        assert!(!covers("foo bar", "foo baz"));
        assert!(!covers("foo bar", "foo"));
    }

    #[test]
    fn trailing_wildcard_needs_one_or_more_further_arguments() {
        assert!(covers("foo bar *", "foo bar -a"));
        assert!(covers("foo bar *", "foo bar -a -b"));
        assert!(!covers("foo bar *", "foo bar"));
        assert!(!covers("foo bar *", "foo baz"));
        assert!(covers("foo -a *", "foo -a file"));
        assert!(!covers("foo -a *", "foo -a"));
    }

    #[test]
    fn argument_boundaries_are_whole_arguments() {
        assert!(!covers("foo bar *", "foo barcode x"));
        assert!(!covers("foo bar", "foo barcode"));
    }

    #[test]
    fn trailing_wildcard_rule_with_relative_program_still_matches_by_executable_path() {
        let temporary_directory = tempfile::Builder::new().prefix("ylva-").tempdir().unwrap();
        let launch_directory = temporary_directory.path();
        let executable_path = launch_directory.join("tools/run.sh");
        std::fs::create_dir_all(executable_path.parent().unwrap()).unwrap();
        std::fs::write(&executable_path, "").unwrap();
        let rule = CommandRule::parse("./tools/run.sh *").unwrap();
        let command_for = |source: &str| command_at(source, launch_directory, true);

        assert!(rule.matches(&command_for("./tools/run.sh -a -b")));
        assert!(rule.matches(&command_for("tools/run.sh -a")));
        assert!(!rule.matches(&command_for("./tools/run.sh")));
        assert!(!rule.matches(&command_for("./other/run.sh -a")));
    }

    #[test]
    fn program_is_matched_literally() {
        assert!(!covers("make foo", "/usr/bin/make foo"));
        assert!(!covers("/usr/bin/make foo", "make foo"));
        assert!(CommandRule::parse("./tools/*.sh").is_err());
    }

    #[test]
    fn explicit_relative_program_rule_matches_only_same_executable_path() {
        let temporary_directory = tempfile::Builder::new().prefix("ylva-").tempdir().unwrap();
        let launch_directory = temporary_directory.path();
        let executable_path = launch_directory.join("tools/run.sh");
        std::fs::create_dir_all(executable_path.parent().unwrap()).unwrap();
        std::fs::write(&executable_path, "").unwrap();
        let absolute_program = std::fs::canonicalize(&executable_path).unwrap();
        let rule = CommandRule::parse("./tools/run.sh --flag").unwrap();
        let command_for =
            |program: &str| command_at(&format!("{program} --flag"), launch_directory, true);

        for program in [
            "./tools/run.sh".to_string(),
            "tools/run.sh".to_string(),
            absolute_program.to_string_lossy().into_owned(),
        ] {
            assert!(
                rule.matches(&command_for(&program)),
                "the `./` rule must cover path spelling {program:?}"
            );
        }
        assert!(!rule.matches(&command_for("./other/run.sh")));
        assert!(rule.matches(&command_for("./tools/../tools/run.sh")));
        assert!(!rule.matches(&command_for("run.sh")));
        assert!(!rule.matches(&command_for("./tools/run.sh --different")));

        let mut changed_directory_subject = command_for("./tools/run.sh");
        changed_directory_subject.launch_directory_is_current = false;
        assert!(!rule.matches(&changed_directory_subject));

        assert!(!CommandRule::parse("tools/run.sh --flag")
            .unwrap()
            .matches(&command_for(&absolute_program.to_string_lossy())));
        assert!(!CommandRule::parse(".ylva/skills/task.sh")
            .unwrap()
            .matches(&command_for("/home/user/workspace/.ylva/skills/task.sh")));
    }

    #[test]
    fn relative_rule_matches_best_effort_even_when_target_does_not_exist_yet() {
        let temporary_directory = tempfile::Builder::new().prefix("ylva-").tempdir().unwrap();
        let launch_directory = temporary_directory.path();
        let rule = CommandRule::parse("./tools/not-yet-created.sh").unwrap();
        let command_for = |program: &str| command_at(program, launch_directory, true);

        assert!(rule.matches(&command_for("./tools/not-yet-created.sh")));
        assert!(rule.matches(&command_for("tools/not-yet-created.sh")));
        assert!(rule.matches(&command_for(
            &launch_directory
                .join("tools/not-yet-created.sh")
                .to_string_lossy()
        )));
        assert!(!rule.matches(&command_for("tools/other-not-yet-created.sh")));
    }

    #[test]
    fn quoted_star_is_a_literal_argument_not_the_suffix() {
        let rule = CommandRule::parse("grep '*'").unwrap();
        assert_eq!(rule.scope(), CommandRuleScope::Exact);
        assert!(rule.matches(&command("grep '*'")));
        assert!(!rule.matches(&command("grep foo")));
        assert_eq!(
            CommandRule::parse("grep *").unwrap().scope(),
            CommandRuleScope::Prefix
        );
    }

    #[test]
    fn unquoted_glob_and_brace_commands_are_never_covered() {
        assert!(!covers("git log *", "git log *.md"));
        assert!(!covers("git log *", "git log {a,b}"));
        assert!(!covers("git log *", "git log [ab]"));
        assert!(covers("git log *", "git log -- '*.md'"));
    }

    #[test]
    fn plain_and_quoted_tilde_arguments_are_covered_by_placeholders_and_star_alike() {
        for rule in ["git log *", "git log ?"] {
            for source in ["git log ~/x", "git log '~/x'", "git log ~user/x"] {
                assert!(covers(rule, source), "{rule} must cover {source}");
            }
        }
        assert!(covers("git log ? --oneline", "git log ~/x --oneline"));
        // A rule itself must stay literal; its quoted tilde is a literal argument.
        assert!(CommandRule::parse("git log ~/x").is_err());
        assert!(covers("git log '~/x'", "git log '~/x'"));
        assert!(!covers("git log '~/x'", "git log ~/x"));
    }

    #[test]
    fn placeholders_and_star_never_cover_glob_brace_or_parameter_expansion() {
        for rule in ["git log *", "git log ?", "git log ? *"] {
            for source in [
                "git log *.md",
                "git log {a,b}",
                "git log [ab]",
                "git log a?",
            ] {
                assert!(!covers(rule, source), "{rule} must not cover {source}");
            }
        }
        for source in ["git log $VAR", "git log \"$VAR\"", "git log $(other)"] {
            assert!(!covers_script("git log *", source), "{source}");
            assert!(!covers_script("git log ?", source), "{source}");
        }
        // Quoted literal text is not an expansion, whatever it looks like.
        assert!(covers("git log '$VAR'", "git log '$VAR'"));
        assert!(covers("git log *", "git log '$VAR'"));
        assert!(covers("git log ?", "git log '$HOME'"));
    }

    #[test]
    fn one_placeholder_matches_exactly_one_argument_in_its_position() {
        assert!(covers("bd update ? --claim", "bd update ISSUE_ID --claim"));
        assert!(!covers("bd update ? --claim", "bd update --claim"));
        assert!(!covers(
            "bd update ? --claim",
            "bd update FIRST SECOND --claim"
        ));
        assert!(!covers("bd update ? --claim", "bd update ISSUE_ID --done"));
        assert!(!covers("bd update ? --claim", "bd update ISSUE_ID"));
    }

    #[test]
    fn a_placeholder_matches_literal_option_looking_empty_and_quoted_arguments() {
        for source in [
            "grep -n file",
            "grep --color=auto file",
            "grep '' file",
            "grep \"\" file",
            "grep '?' file",
            "grep '*.md' file",
            "grep '[ab]' file",
            "grep '{a,b}' file",
        ] {
            assert!(covers("grep ? file", source), "must cover {source}");
        }
    }

    #[test]
    fn several_placeholders_match_their_own_argument_positions() {
        assert!(covers("tool ? --flag ? end", "tool a --flag b end"));
        assert!(covers("tool ? ?", "tool a b"));
        assert!(!covers("tool ? --flag ? end", "tool a b --flag c end"));
        assert!(!covers("tool ? --flag ? end", "tool a --flag end"));
        assert!(!covers("tool ? ?", "tool a"));
        assert!(!covers("tool ? ?", "tool a b c"));
    }

    #[test]
    fn a_placeholder_may_precede_the_trailing_wildcard() {
        assert!(covers("bd update ? *", "bd update ISSUE_ID --claim"));
        assert!(covers(
            "bd update ? *",
            "bd update ISSUE_ID --claim --force"
        ));
        assert!(!covers("bd update ? *", "bd update ISSUE_ID"));
    }

    #[test]
    fn unquoted_partial_and_program_placeholders_are_invalid() {
        for rule in [
            "? foo", "foo ??", "foo ?bar", "foo bar?", "foo a?b", "foo * ?", "foo ?*",
        ] {
            assert!(
                CommandRule::parse(rule).is_err(),
                "{rule:?} must be rejected"
            );
        }
    }

    #[test]
    fn quoted_question_marks_remain_literal_arguments_and_programs() {
        assert!(covers("grep '?' file", "grep '?' file"));
        assert!(covers("grep \"a?b\" file", "grep 'a?b' file"));
        assert!(!covers("grep '?' file", "grep x file"));
        assert!(covers("'?' arg", "'?' arg"));
        assert!(!covers("'?' arg", "? arg"));
        assert!(CommandRule::parse("grep 'a?b' file").is_ok());
    }

    #[test]
    fn edited_rules_report_placeholder_arity_and_keep_literal_mismatches_generic() {
        let subject = command("bd update ISSUE_ID --claim");
        assert!(CommandRule::parse_for_command("bd update ? --claim", &subject).is_ok());
        let short = CommandRule::parse_for_command("bd update ? ? --claim", &subject).unwrap_err();
        assert!(short.0.contains("exactly one argument"), "{short}");
        let missing = CommandRule::parse_for_command("bd update ?", &subject).unwrap_err();
        assert!(missing.0.contains("exactly one argument"), "{missing}");
        let literal = CommandRule::parse_for_command("bd update ? --done", &subject).unwrap_err();
        assert!(literal.0.contains("does not match"), "{literal}");
        let widened =
            CommandRule::parse_for_command("bd update ? --claim *", &subject).unwrap_err();
        assert!(widened.0.contains("further argument"), "{widened}");
    }

    #[test]
    fn assignment_prefixed_commands_are_never_covered() {
        assert!(!covers("make test", "CC=gcc make test"));
    }

    #[test]
    fn invalid_rules_are_rejected() {
        for rule in [
            "",
            "*",
            "foo **",
            "foo * bar",
            "foo *.md",
            "foo {a,b}",
            "foo | bar",
            "foo; bar",
            "FOO=1 foo",
            "foo &",
            "foo > out",
            "foo $(bar)",
            "foo ~/x",
            "foo\nbar",
            "foo '",
        ] {
            assert!(
                CommandRule::parse(rule).is_err(),
                "{rule:?} must be rejected"
            );
        }
    }

    #[test]
    fn non_grantable_table_rejects_rules() {
        for rule in [
            "python -c 'print(1)'",
            "python3 *",
            "node -e 'x'",
            "node --eval=x",
            "perl -e x",
            "ruby -e x",
            "php -r x",
            "sh -c x",
            "bash -lc x",
            "zsh -c x",
            "env FOO=1 make",
            "xargs rm",
            "sudo ls",
            "nohup ls",
            "time ls",
            "timeout 5 ls",
            "watch ls",
            "find . -exec rm {} +",
            "find . *",
            "rm -rf *",
            "rm *",
            "dd *",
            "mkfs.ext4 *",
            "chmod 777 *",
            "chown me *",
            "mv a *",
            "cd /tmp",
            "pushd /tmp",
            "export A=b",
            "source env.sh",
        ] {
            assert!(
                CommandRule::parse(rule).is_err(),
                "{rule:?} must be rejected"
            );
        }
    }

    #[test]
    fn destructive_programs_allow_exact_arguments_and_interpreters_allow_files() {
        assert!(CommandRule::parse("rm build.log").is_ok());
        let interpreter_rule = CommandRule::parse("python3 script.py").unwrap();
        assert!(interpreter_rule.is_wider());
        assert!(!CommandRule::parse("git status").unwrap().is_wider());
        assert!(CommandRule::parse("git log *").unwrap().is_wider());
    }

    #[test]
    fn a_placeholder_counts_as_a_wildcard_for_the_non_grantable_table() {
        for rule in [
            "rm ?",
            "rm -rf ?",
            "dd ?",
            "mkfs.ext4 ?",
            "chmod 777 ?",
            "chown me ?",
            "mv a ?",
            "find . ?",
            "python3 ?",
            "node ? script.js",
        ] {
            assert!(
                CommandRule::parse(rule).is_err(),
                "{rule:?} must be rejected"
            );
        }
        assert!(CommandRule::parse("bd update ? --claim")
            .unwrap()
            .is_wider());
        assert_eq!(
            CommandRule::parse("bd update ? --claim").unwrap().scope(),
            CommandRuleScope::Exact
        );
    }

    #[test]
    fn quoted_dollar_and_tilde_literals_are_grantable() {
        for rule in ["grep '$HOME' file", "grep '~/x' file", "git log '$VAR'"] {
            assert!(
                CommandRule::parse(rule).is_ok(),
                "{rule:?} must be accepted"
            );
        }
        assert!(CommandRule::parse("grep $HOME file").is_err());
        assert!(CommandRule::parse("grep ~/x file").is_err());
    }

    #[test]
    fn inline_code_subjects_are_not_covered_even_by_a_matching_text() {
        let subject = command("python -c 'print(1)'");
        let rule = CommandRule {
            text: "python -c print(1)".to_string(),
            tokens: subject
                .tokens
                .iter()
                .cloned()
                .map(RuleToken::Literal)
                .collect(),
            trailing_wildcard: false,
        };
        assert!(!rule.matches(&subject));
    }

    #[test]
    fn proposal_copies_up_to_four_leading_tokens_and_appends_a_suffix() {
        let propose = |source: &str| propose_command_rule(&command(source)).map(|rule| rule.text);
        assert_eq!(propose("git status").as_deref(), Some("git status"));
        assert_eq!(
            propose("cargo test --lib").as_deref(),
            Some("cargo test --lib")
        );
        assert_eq!(
            propose("cargo test --lib grants::tests").as_deref(),
            Some("cargo test --lib grants::tests")
        );
        assert_eq!(
            propose("cargo test --lib --release --quiet name").as_deref(),
            Some("cargo test --lib --release *")
        );
        assert_eq!(
            propose("git log -- src/main.rs").as_deref(),
            Some("git log -- *")
        );
        assert_eq!(
            propose("git commit -m 'msg'").as_deref(),
            Some("git commit -m *")
        );
        assert_eq!(propose("ls ./src").as_deref(), Some("ls *"));
        assert_eq!(propose("make").as_deref(), Some("make"));
        // The proposal algorithm is unchanged: a plain tilde argument stops
        // the literal run and is covered by the trailing `*` it adds.
        assert_eq!(propose("git log ~/x").as_deref(), Some("git log *"));
        assert_eq!(propose("git log *.md"), None);
    }

    #[test]
    fn repeated_slashes_in_relative_rule_remain_launch_directory_relative() {
        let rule = CommandRule::parse(".//tools/run.sh").unwrap();
        assert!(rule.matches(&command("./tools/run.sh")));
        assert!(!rule.matches(&command("/tools/run.sh")));
    }

    #[test]
    fn absolute_executable_outside_launch_directory_is_not_matched_after_directory_change() {
        let rule = CommandRule::parse("./../other/run.sh").unwrap();
        let subject = command_at("/other/run.sh", Path::new("/work"), false);
        assert!(!rule.matches(&subject));
    }

    #[test]
    fn absolute_executable_under_launch_directory_proposes_relative_rule() {
        let temporary_directory = tempfile::Builder::new().prefix("ylva-").tempdir().unwrap();
        let launch_directory = temporary_directory.path();
        let executable_path = launch_directory.join(".ylva/skills/task.sh");
        std::fs::create_dir_all(executable_path.parent().unwrap()).unwrap();
        std::fs::write(&executable_path, "").unwrap();
        let absolute_program = std::fs::canonicalize(&executable_path).unwrap();
        let subject = command_at(&absolute_program.to_string_lossy(), launch_directory, true);

        let rule = propose_command_rule(&subject).unwrap();
        assert_eq!(rule.text(), "./.ylva/skills/task.sh");
        assert!(rule.matches(&subject));
        assert!(CommandRule::parse_for_command(rule.text(), &subject).is_ok());

        let mut changed_directory_subject = subject.clone();
        changed_directory_subject.launch_directory_is_current = false;
        let changed_directory_rule = propose_command_rule(&changed_directory_subject).unwrap();
        assert_eq!(changed_directory_rule.text(), "./.ylva/skills/task.sh");
        assert!(changed_directory_rule.matches(&changed_directory_subject));
    }

    #[test]
    fn proposal_is_none_for_non_grantable_commands() {
        assert_eq!(propose_command_rule(&command("python -c 'x'")), None);
        assert_eq!(propose_command_rule(&command("sudo ls")), None);
        assert_eq!(propose_command_rule(&command("cd /tmp")), None);
        assert_eq!(propose_command_rule(&command("git log *.md")), None);
    }

    #[test]
    fn proposed_rules_roundtrip_through_parse() {
        let subject = command("git log --format 'a b' file");
        let rule = propose_command_rule(&subject).unwrap();
        assert_eq!(rule.text(), "git log --format *");
        assert!(CommandRule::parse(rule.text()).is_ok());
    }

    #[test]
    fn edited_rule_must_keep_the_program_and_match_the_command() {
        let subject = command("make foo");
        assert!(CommandRule::parse_for_command("make *", &subject).is_ok());
        assert!(CommandRule::parse_for_command("make foo", &subject).is_ok());
        assert!(CommandRule::parse_for_command("make ?", &subject).is_ok());
        assert!(CommandRule::parse_for_command("make bar", &subject).is_err());
        assert!(CommandRule::parse_for_command("*", &subject).is_err());
        assert!(CommandRule::parse_for_command("/usr/bin/make foo", &subject).is_err());
        let error = CommandRule::parse_for_command("make foo *", &subject).unwrap_err();
        assert!(error.0.contains("further argument"), "{error}");
        assert!(CommandRule::parse_for_command("make foo\n", &subject).is_ok());
        assert!(CommandRule::parse_for_command("make foo\nrm x", &subject).is_err());
    }

    #[test]
    fn edited_rule_cannot_reintroduce_a_non_grantable_wildcard() {
        let subject = command("rm build.log");
        assert!(CommandRule::parse_for_command("rm *", &subject).is_err());
        assert!(CommandRule::parse_for_command("rm ?", &subject).is_err());
        assert!(CommandRule::parse_for_command("rm build.log", &subject).is_ok());
    }

    #[test]
    fn edited_relative_rule_must_keep_the_canonical_executable_path() {
        let temporary_directory = tempfile::Builder::new().prefix("ylva-").tempdir().unwrap();
        let launch_directory = temporary_directory.path();
        for relative in ["tools/run.sh", "other/run.sh"] {
            let executable_path = launch_directory.join(relative);
            std::fs::create_dir_all(executable_path.parent().unwrap()).unwrap();
            std::fs::write(&executable_path, "").unwrap();
        }
        let subject = command_at("./tools/run.sh --flag", launch_directory, true);

        assert!(CommandRule::parse_for_command("./tools/run.sh --flag", &subject).is_ok());
        assert!(CommandRule::parse_for_command("./other/run.sh --flag", &subject).is_err());
        // `tools/run.sh` (no `./` prefix) is a literal program token, not an
        // executable-path rule, so it is compared to the subject's literal
        // program text (`./tools/run.sh`) and does not match.
        assert!(CommandRule::parse_for_command("tools/run.sh --flag", &subject).is_err());
    }
}
